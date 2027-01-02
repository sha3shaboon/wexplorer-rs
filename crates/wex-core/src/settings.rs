//! The Settings app's model: its pages, the settings on each and where they
//! live in `config.toml`, their values in a [`Config`], search, and where
//! everything goes on the page.
//!
//! The app edits the config file one line at a time (see
//! [`crate::config::set_value`]), so comments and the user's own lines stay.

use crate::config::{self, Config};
use crate::geom::Rect;
use crate::symbols;

/// How a setting is changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    /// On or off.
    Toggle,
    /// One of these values (TOML strings), each with its label.
    Choice(&'static [(&'static str, &'static str)]),
    /// A number from `min` to `max` in steps of `step` (`int`: a whole
    /// number in the file).
    Slider { min: f32, max: f32, step: f32, int: bool },
    /// Free text.
    Text { placeholder: &'static str },
    /// A colour from these swatches (hex, name); the first, with no
    /// colour, leaves it to the scheme (the line is commented out).
    Color(&'static [(&'static str, &'static str)]),
}

/// One setting: a key of `[section]` in the config file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub section: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    pub control: Control,
    /// More words search finds it by.
    pub keywords: &'static str,
}

/// Settings shown together on a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Group {
    pub title: &'static str,
    pub settings: &'static [Setting],
}

/// The pages in the navigation rail, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PageId {
    #[default]
    Home,
    Personalization,
    Taskbar,
    Start,
    Widgets,
    Island,
    Files,
    Multitasking,
    Surface,
    Notifications,
    Weather,
    Accessibility,
    Shell,
    /// What each undocumented piece of Windows the shell uses is doing (M26).
    Compatibility,
    Windows,
}

impl PageId {
    pub const ALL: [PageId; 15] = [
        PageId::Home,
        PageId::Personalization,
        PageId::Taskbar,
        PageId::Start,
        PageId::Widgets,
        PageId::Island,
        PageId::Files,
        PageId::Multitasking,
        PageId::Surface,
        PageId::Notifications,
        PageId::Weather,
        PageId::Accessibility,
        PageId::Shell,
        PageId::Compatibility,
        PageId::Windows,
    ];

    /// The page's name on the command line (`wexplorer --settings taskbar`).
    pub fn slug(self) -> &'static str {
        match self {
            PageId::Home => "home",
            PageId::Personalization => "personalization",
            PageId::Taskbar => "taskbar",
            PageId::Start => "start",
            PageId::Widgets => "widgets",
            PageId::Island => "island",
            PageId::Files => "files",
            PageId::Multitasking => "multitasking",
            PageId::Surface => "surface",
            PageId::Notifications => "notifications",
            PageId::Weather => "weather",
            PageId::Accessibility => "accessibility",
            PageId::Shell => "shell",
            PageId::Compatibility => "compatibility",
            PageId::Windows => "windows",
        }
    }

    /// A page by its slug (or the start of it), any case.
    pub fn from_slug(s: &str) -> Option<PageId> {
        let s = s.trim().to_ascii_lowercase();
        if s.is_empty() {
            return None;
        }
        Self::ALL.iter().copied().find(|p| p.slug() == s).or_else(|| Self::ALL.iter().copied().find(|p| p.slug().starts_with(&s)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    pub id: PageId,
    pub title: &'static str,
    /// Under the title.
    pub subtitle: &'static str,
    pub icon: char,
    /// Which of the tonal tints (see [`crate::material::TINT_NAMES`]).
    pub tint: usize,
    pub groups: &'static [Group],
}

/// A page of Windows' own Settings app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub title: &'static str,
    pub help: &'static str,
    pub uri: &'static str,
    pub icon: char,
    pub tint: usize,
    pub keywords: &'static str,
}

/// The tints by name.
pub mod tint {
    pub const YELLOW: usize = 0;
    pub const BLUE: usize = 1;
    pub const RED: usize = 2;
    pub const GREEN: usize = 3;
    pub const TEAL: usize = 4;
    pub const ORANGE: usize = 5;
}

const fn toggle(section: &'static str, key: &'static str, title: &'static str, help: &'static str, keywords: &'static str) -> Setting {
    Setting { section, key, title, help, control: Control::Toggle, keywords }
}

const fn choice(
    section: &'static str,
    key: &'static str,
    title: &'static str,
    help: &'static str,
    options: &'static [(&'static str, &'static str)],
    keywords: &'static str,
) -> Setting {
    Setting { section, key, title, help, control: Control::Choice(options), keywords }
}

pub const MODE: Setting = choice(
    "theme",
    "mode",
    "Mode",
    "Light or dark, or follow Windows",
    &[("light", "Light"), ("dark", "Dark"), ("auto", "Auto")],
    "theme dark light colour color appearance",
);

const fn color(
    section: &'static str,
    key: &'static str,
    title: &'static str,
    help: &'static str,
    swatches: &'static [(&'static str, &'static str)],
    keywords: &'static str,
) -> Setting {
    Setting { section, key, title, help, control: Control::Color(swatches), keywords }
}

const fn slider(
    section: &'static str,
    key: &'static str,
    title: &'static str,
    help: &'static str,
    (min, max, step): (f32, f32, f32),
    keywords: &'static str,
) -> Setting {
    Setting { section, key, title, help, control: Control::Slider { min, max, step, int: false }, keywords }
}

/// Accent swatches.
const ACCENTS: &[(&str, &str)] = &[
    ("", "Automatic"),
    ("#0067C0", "Blue"),
    ("#4F5BD5", "Indigo"),
    ("#8E44AD", "Purple"),
    ("#9C4A5A", "Raspberry"),
    ("#D13438", "Red"),
    ("#FF7A3D", "Orange"),
    ("#E3B53B", "Sunflower"),
    ("#3C6E3A", "Forest"),
    ("#3DDC97", "Mint"),
    ("#0099BC", "Teal"),
    ("#7A7574", "Grey"),
];
/// Surface swatches for light mode.
const LIGHT_SURFACES: &[(&str, &str)] = &[
    ("", "Automatic"),
    ("#FFFFFF", "White"),
    ("#F4EEE3", "Cream"),
    ("#EAF3FB", "Mist"),
    ("#F1ECF7", "Lilac"),
    ("#EAF4EC", "Sage"),
    ("#F7ECEC", "Rose"),
];
/// Surface swatches for dark mode.
const DARK_SURFACES: &[(&str, &str)] = &[
    ("", "Automatic"),
    ("#000000", "Black"),
    ("#141414", "Graphite"),
    ("#0A1622", "Navy"),
    ("#0B1A1E", "Deep teal"),
    ("#16101E", "Plum"),
    ("#1A0F0C", "Ember"),
];
/// Glass tints.
const TINTS: &[(&str, &str)] = &[
    ("", "None"),
    ("#7AA2FF", "Blue"),
    ("#B38CFF", "Purple"),
    ("#FF8FB1", "Pink"),
    ("#FF9F5A", "Orange"),
    ("#FFD166", "Gold"),
    ("#3DDC97", "Mint"),
    ("#5AD1E6", "Teal"),
];

/// The fonts offered (any installed font works in the file).
const FONTS: &[(&str, &str)] = &[
    ("Segoe UI Variable", "Segoe UI Variable"),
    ("Google Sans Flex", "Google Sans Flex"),
    ("Segoe UI", "Segoe UI"),
    ("Bahnschrift", "Bahnschrift"),
    ("Trebuchet MS", "Trebuchet MS"),
    ("Georgia", "Georgia"),
    ("Cascadia Code", "Cascadia Code"),
];

const PERSONALIZATION: &[Group] = &[
    Group {
        title: "Colour",
        settings: &[
            MODE,
            choice(
                "theme",
                "color_source",
                "Colours from",
                "Your wallpaper, or Windows' accent colour",
                &[("wallpaper", "Wallpaper"), ("accent", "Accent colour")],
                "dynamic color colour accent wallpaper",
            ),
            choice(
                "theme",
                "scheme",
                "Colour style",
                "How colourful the accent is",
                &[
                    ("tonal_spot", "Calm"),
                    ("vibrant", "Vivid"),
                    ("expressive", "Bold"),
                    ("fidelity", "True to source"),
                    ("neutral", "Grey"),
                ],
                "palette scheme colorful vibrant calm",
            ),
            choice(
                "theme",
                "app_icons",
                "App icons",
                "Each app's own icon, or well-known apps as line symbols",
                &[("pictures", "Own icons"), ("symbols", "Line symbols")],
                "icons shapes",
            ),
        ],
    },
    Group {
        title: "Glass",
        settings: &[
            choice(
                "theme",
                "transparency",
                "Transparency",
                "See-through surfaces; Auto follows Windows' Transparency effects",
                &[("on", "On"), ("auto", "Auto"), ("off", "Off")],
                "glass blur acrylic transparent",
            ),
            Setting {
                section: "theme",
                key: "glass",
                title: "How see-through",
                help: "From solid to the most glass that keeps text readable",
                control: Control::Slider { min: 0.0, max: 1.0, step: 0.05, int: false },
                keywords: "glass opacity blur",
            },
            choice(
                "theme",
                "glass_source",
                "Behind the glass",
                "A blurred copy of the wallpaper (any PC), or Windows' own blur",
                &[("wallpaper", "Wallpaper"), ("system", "Windows")],
                "blur backdrop dwm",
            ),
            color("theme", "glass_tint", "Glass tint", "A colour washed into the glass", TINTS, "glass tint colour color wash"),
            slider(
                "theme",
                "glass_tint_strength",
                "Tint strength",
                "How strongly the tint colours the glass",
                (0.0, 1.0, 0.05),
                "glass tint strength",
            ),
        ],
    },
    Group {
        title: "Colours for each mode",
        settings: &[
            color(
                "theme.light",
                "accent",
                "Light mode accent",
                "Buttons, switches and highlights in light mode",
                ACCENTS,
                "accent colour color light",
            ),
            color(
                "theme.light",
                "surface",
                "Light mode surfaces",
                "The taskbar, menus and windows in light mode",
                LIGHT_SURFACES,
                "surface background colour color light",
            ),
            color(
                "theme.dark",
                "accent",
                "Dark mode accent",
                "Buttons, switches and highlights in dark mode",
                ACCENTS,
                "accent colour color dark",
            ),
            color(
                "theme.dark",
                "surface",
                "Dark mode surfaces",
                "The taskbar, menus and windows in dark mode",
                DARK_SURFACES,
                "surface background colour color dark oled black",
            ),
        ],
    },
    Group {
        title: "Shape and text",
        settings: &[
            slider(
                "theme",
                "roundness",
                "Corners",
                "From square to rounder than designed",
                (0.0, 1.5, 0.25),
                "corners round radius square shape",
            ),
            choice("theme", "font_family", "Font", "The font every surface writes in", FONTS, "font typeface family text"),
            slider("theme", "text_scale", "Text size", "Every text larger or smaller", (0.9, 1.2, 0.05), "text size font bigger smaller"),
            Setting {
                section: "theme",
                key: "icon_pack",
                title: "Icon pack",
                help: "A folder of icons for folders, files and the shell's symbols",
                control: Control::Text { placeholder: "C:\\Users\\you\\Icons\\Pack" },
                keywords: "icons icon pack folder symbols",
            },
        ],
    },
    Group {
        title: "Desktop",
        settings: &[
            toggle(
                "desktop",
                "widgets",
                "Desktop widgets",
                "A big clock, the date, the weather and a focus timer",
                "clock widgets focus today",
            ),
            choice(
                "desktop",
                "wallpaper",
                "Wallpaper",
                "Liquid, wexplorer's own (light or dark with the shell), or the one Windows is set to",
                &[("wexplorer", "Liquid"), ("spotlight", "Windows Spotlight"), ("", "Windows' wallpaper")],
                "background wallpaper picture liquid glass spotlight",
            ),
            Setting {
                section: "desktop",
                key: "slideshow",
                title: "Slideshow folder",
                help: "Its pictures take turns as the wallpaper",
                control: Control::Text { placeholder: "C:\\Users\\you\\Pictures\\Wallpapers" },
                keywords: "slideshow background folder pictures change",
            },
            Setting {
                section: "desktop",
                key: "slideshow_minutes",
                title: "Change picture every",
                help: "Minutes",
                control: Control::Slider { min: 1.0, max: 360.0, step: 1.0, int: true },
                keywords: "slideshow interval minutes",
            },
            toggle("desktop", "shuffle", "Shuffle", "The slideshow in a random order", "slideshow shuffle random"),
            choice(
                "desktop",
                "mode",
                "Wallpaper fit",
                "How the picture fills the screen",
                &[("fill", "Fill"), ("fit", "Fit"), ("stretch", "Stretch"), ("center", "Centre"), ("tile", "Tile"), ("span", "Span")],
                "background wallpaper picture",
            ),
            Setting {
                section: "desktop",
                key: "wallpaper_dark",
                title: "Dark mode picture",
                help: "Shown in dark mode instead (the wallpaper is then light mode's)",
                control: Control::Text { placeholder: "C:\\Users\\you\\Pictures\\night.jpg" },
                keywords: "wallpaper dark night picture mode",
            },
            Setting {
                section: "desktop",
                key: "timed",
                title: "Pictures by time of day",
                help: "A folder of pictures named by the time each starts, such as 07-00.jpg",
                control: Control::Text { placeholder: "C:\\Users\\you\\Pictures\\Day" },
                keywords: "wallpaper time day night dynamic timed",
            },
        ],
    },
    Group {
        title: "Moving wallpaper",
        settings: &[
            choice(
                "desktop",
                "live",
                "Moving wallpaper",
                "A looping video or a shader behind the desktop; it rests when unseen",
                &[("off", "Off"), ("video", "Video"), ("shader", "Shader")],
                "live animated video shader moving wallpaper",
            ),
            choice(
                "desktop",
                "shader",
                "Shader",
                "What the shader draws",
                crate::livewall::SHADERS,
                "shader aurora waves nebula gradient particles",
            ),
            Setting {
                section: "desktop",
                key: "video",
                title: "Video",
                help: "Looped without sound",
                control: Control::Text { placeholder: "C:\\Users\\you\\Videos\\loop.mp4" },
                keywords: "video live wallpaper mp4 webm",
            },
            slider("desktop", "shader_speed", "Speed", "How fast the shader moves", (0.25, 3.0, 0.25), "speed shader"),
            toggle("desktop", "live_pointer", "Follow the pointer", "The shader leans toward the pointer", "pointer mouse shader"),
            toggle("desktop", "live_music", "Move with music", "The shader breathes with what is playing", "music audio shader"),
            toggle(
                "desktop",
                "live_on_battery",
                "Keep moving on battery",
                "Otherwise it rests on battery (always with battery saver on)",
                "battery power live wallpaper",
            ),
        ],
    },
];

const TASKBAR: &[Group] = &[
    Group {
        title: "Look",
        settings: &[
            choice(
                "taskbar",
                "style",
                "Style",
                "Islands float apart; a bar spans the screen; a dock floats in one piece; a lens holds everything in one capsule; a shelf stands on the desktop; a rail grows from a hairline",
                &[("islands", "Islands"), ("bar", "Bar"), ("dock", "Dock"), ("lens", "Lens"), ("shelf", "Shelf"), ("rail", "Rail")],
                "dock islands bar lens shelf rail taskbar look",
            ),
            choice(
                "taskbar",
                "alignment",
                "Alignment",
                "Where Start and the apps sit",
                &[("center", "Centre"), ("left", "Left")],
                "center left align",
            ),
            choice(
                "taskbar",
                "position",
                "Position",
                "Which edge of the screen",
                &[("bottom", "Bottom"), ("top", "Top"), ("left", "Left"), ("right", "Right")],
                "edge top bottom left right vertical side",
            ),
            choice(
                "taskbar",
                "indicator_style",
                "Running apps",
                "The mark under an open app",
                &[("dot", "Dot"), ("line", "Line")],
                "indicator dot line",
            ),
            toggle(
                "taskbar",
                "auto_hide",
                "Hide automatically",
                "Out of sight until the pointer reaches the screen's edge",
                "autohide auto hide hidden full screen space",
            ),
        ],
    },
    Group {
        title: "Buttons",
        settings: &[
            toggle("taskbar", "search_button", "Search button", "A search button next to Start", "search"),
            toggle("taskbar", "show_labels", "Window titles", "Names next to the icons (bar style)", "labels titles names"),
            choice(
                "taskbar",
                "combine",
                "Combine buttons",
                "One button per app, or one per window",
                &[("always", "Always"), ("never", "Never")],
                "group combine windows",
            ),
            choice(
                "taskbar",
                "middle_click",
                "Middle click",
                "What the middle mouse button does on an app",
                &[("close", "Close"), ("new", "New window"), ("none", "Nothing")],
                "mouse wheel click",
            ),
            toggle("taskbar", "show_date", "Date", "The date under the clock", "clock date time"),
        ],
    },
    Group {
        title: "Live meters",
        settings: &[
            toggle(
                "taskbar.meters",
                "show",
                "Live meters",
                "Tiny graphs beside the tray; click one for the system monitor",
                "meters cpu memory ram network graph monitor",
            ),
            toggle("taskbar.meters", "cpu", "Processor", "How busy the CPU is", "cpu processor meter"),
            toggle("taskbar.meters", "memory", "Memory", "How much RAM is in use", "ram memory meter"),
            toggle("taskbar.meters", "network", "Network", "Download speed", "network download upload speed meter"),
            toggle("taskbar.meters", "gpu", "GPU", "How busy the graphics card is", "gpu graphics meter"),
            toggle("taskbar.meters", "disk", "Disk", "How busy the busiest drive is", "disk drive meter"),
        ],
    },
    Group {
        title: "Monitors",
        settings: &[
            toggle("taskbar", "all_monitors", "Every monitor", "A taskbar on each screen", "multiple monitors screens displays"),
            toggle("taskbar", "clock_on_all", "Clock everywhere", "The clock on every taskbar", "clock monitors"),
        ],
    },
    Group {
        title: "Devices",
        settings: &[
            toggle(
                "hardware",
                "privacy",
                "Microphone, camera and location",
                "An icon while an app is using one",
                "privacy microphone camera webcam location in use",
            ),
            toggle("hardware", "eject", "Safely remove hardware", "An icon to eject USB drives and cards", "eject usb drive remove safely"),
            toggle(
                "hardware",
                "autoplay",
                "AutoPlay",
                "Ask what to do when a drive is plugged in (Windows' AutoPlay settings still apply)",
                "autoplay usb drive inserted",
            ),
        ],
    },
];

const START: &[Group] = &[Group {
    title: "Start",
    settings: &[
        choice(
            "start",
            "style",
            "Style",
            "Mosaic: live tiles in groups. Spotlight: search first. Deck: a Now pane beside your apps",
            &[("mosaic", "Mosaic"), ("spotlight", "Spotlight"), ("deck", "Deck"), ("classic", "Classic")],
            "layout look design tiles",
        ),
        toggle(
            "start",
            "live_tiles",
            "Live tiles",
            "The weather, your next event, what plays and the system, updated only when they change",
            "widgets weather calendar music",
        ),
        toggle(
            "start",
            "suggestions",
            "Suggestions",
            "Apps you open at this time of day, new apps and the file you were just in, learned on this PC only",
            "suggested for you recommendations",
        ),
        Setting {
            section: "start",
            key: "columns",
            title: "Apps per row",
            help: "How many pinned apps fit across Start",
            control: Control::Slider { min: 3.0, max: 10.0, step: 1.0, int: true },
            keywords: "pinned grid columns",
        },
        choice(
            "start",
            "align",
            "Opens",
            "Above the Start button, or in the middle",
            &[("left", "By the button"), ("center", "Centred")],
            "position align",
        ),
        toggle("start", "show_recent", "Recent files", "\"Jump back in\" with the files you opened last", "recent jump back files"),
        toggle("start", "win_key", "Windows key", "The Windows key alone opens Start", "keyboard win key"),
        toggle("start", "search_files", "Files in search", "Search finds your files by name as you type", "files find documents index"),
    ],
}];

const FILES: &[Group] = &[
    Group {
        title: "Folders",
        settings: &[
            choice(
                "files",
                "view",
                "View",
                "How folders open",
                &[
                    ("cards", "Cards"),
                    ("details", "Details"),
                    ("tiles", "Tiles"),
                    ("medium", "Medium"),
                    ("large", "Large"),
                    ("extra-large", "Extra large"),
                ],
                "icons list details cards view",
            ),
            choice(
                "files",
                "sort",
                "Sort by",
                "The order of a new window",
                &[("name", "Name"), ("modified", "Date"), ("type", "Type"), ("size", "Size")],
                "order sort",
            ),
            toggle("files", "sort_descending", "Reverse order", "Z to A, newest or biggest first", "descending"),
            toggle("files", "preview", "Preview pane", "Show what a file holds beside the list", "preview pane"),
        ],
    },
    Group {
        title: "Search",
        settings: &[toggle(
            "files",
            "search_index",
            "Instant search",
            "The search box finds names in every folder below, as you type",
            "index find search subfolders everywhere",
        )],
    },
    Group {
        title: "Opening",
        settings: &[toggle(
            "files",
            "open_folders",
            "Open folders here",
            "Win+E, desktop folders and \"explorer.exe PATH\" open wexplorer's windows",
            "explorer win+e default file manager",
        )],
    },
    Group {
        title: "Downloads",
        settings: &[
            Setting {
                section: "downloads",
                key: "folder",
                title: "Save downloads to",
                help: "A folder; empty: your Downloads folder",
                control: Control::Text { placeholder: "Downloads" },
                keywords: "download manager folder save location",
            },
            Setting {
                section: "downloads",
                key: "connections",
                title: "Connections per file",
                help: "More connections fetch a file faster from servers that allow it",
                control: Control::Slider { min: 1.0, max: 16.0, step: 1.0, int: true },
                keywords: "download manager speed segments threads parallel",
            },
            Setting {
                section: "downloads",
                key: "max_active",
                title: "Downloads at once",
                help: "The rest wait their turn",
                control: Control::Slider { min: 1.0, max: 8.0, step: 1.0, int: true },
                keywords: "download manager queue concurrent simultaneous",
            },
            choice(
                "downloads",
                "speed_limit",
                "Speed limit",
                "For all downloads together, to leave room for everything else",
                &crate::downloads::LIMITS,
                "download manager bandwidth throttle limit",
            ),
            Setting {
                section: "downloads",
                key: "schedule",
                title: "Download only between",
                help: "Times such as 1:00-7:00; empty: any time",
                control: Control::Text { placeholder: "e.g. 1:00-7:00" },
                keywords: "download manager schedule night time start stop",
            },
            toggle(
                "downloads",
                "browser",
                "Take over browser downloads",
                "With the wexplorer extension in Edge, Chrome or Firefox, every download comes here",
                "download manager browser extension edge chrome firefox",
            ),
            Setting {
                section: "downloads",
                key: "exclude",
                title: "Sites the browser keeps",
                help: "Sites separated by semicolons; their downloads stay in the browser",
                control: Control::Text { placeholder: "e.g. bank.example.com; drive.google.com" },
                keywords: "download manager browser exclude skip sites",
            },
            toggle(
                "downloads",
                "notify",
                "Tell me when a download finishes",
                "With Open and Show in folder",
                "download manager notification toast",
            ),
        ],
    },
];

const MULTITASKING: &[Group] = &[
    Group {
        title: "Windows",
        settings: &[
            toggle("switcher", "alt_tab", "Alt+Tab", "The switcher with live previews", "alt tab switch windows"),
            toggle("switcher", "task_view", "Task View", "Win+Tab: every window and your desktops", "win tab overview"),
            toggle("switcher", "virtual_desktops", "Virtual desktops", "Win+Ctrl+Left, Right, D and F4", "desktops workspaces"),
            toggle("switcher", "snap", "Snap", "Win+arrows and Win+Z snap layouts", "snap layouts tile windows"),
            toggle("switcher", "snap_assist", "Snap assist", "After a snap, pick what fills the rest of the screen", "snap assist groups"),
            toggle(
                "switcher",
                "snap_hover",
                "Layouts on the maximize button",
                "Rest the pointer on a window's maximize button to pick a layout",
                "snap layouts maximize button hover",
            ),
            toggle(
                "switcher",
                "snap_bar",
                "Snap bar",
                "Drag a window to the top of the screen and drop it into a layout",
                "snap bar drag top layouts",
            ),
            toggle("switcher", "shake", "Title bar shake", "Shake a window by its title bar to minimize the others", "aero shake minimize"),
        ],
    },
    Group {
        title: "Tiling",
        settings: &[
            toggle(
                "tiling",
                "enabled",
                "Tiling",
                "Windows tile as they open, with i3's keys (Win+Shift+E turns it on and off)",
                "tile tiling i3 window manager arrange keyboard",
            ),
            choice(
                "tiling",
                "layout",
                "Layout",
                "How new desktops arrange windows (Win+Shift+W changes it there)",
                &[("tree", "Manual splits"), ("columns", "Scrolling columns"), ("master", "Main and stack"), ("spiral", "Spiral")],
                "tiling layout columns spiral master stack tree split",
            ),
            Setting {
                section: "tiling",
                key: "gaps_inner",
                title: "Gaps between windows",
                help: "Pixels between tiled windows",
                control: Control::Slider { min: 0.0, max: 32.0, step: 2.0, int: true },
                keywords: "tiling gaps spacing margin",
            },
            Setting {
                section: "tiling",
                key: "gaps_outer",
                title: "Gaps at the edges",
                help: "Pixels round the edge of the screen",
                control: Control::Slider { min: 0.0, max: 32.0, step: 2.0, int: true },
                keywords: "tiling gaps spacing margin edge",
            },
            toggle("tiling", "outline", "Focus outline", "An accent outline round the window you're using", "tiling border outline focus"),
            toggle("tiling", "animate", "Slide windows", "Windows move to their new places smoothly", "tiling animation motion slide"),
            Setting {
                section: "tiling",
                key: "column_width",
                title: "Column width",
                help: "Scrolling columns: a new column's share of the screen",
                control: Control::Slider { min: 0.25, max: 1.0, step: 0.05, int: false },
                keywords: "tiling columns width scrolling",
            },
            Setting {
                section: "tiling",
                key: "master_ratio",
                title: "Main window share",
                help: "Main and stack: how much of the screen the main window takes",
                control: Control::Slider { min: 0.3, max: 0.8, step: 0.05, int: false },
                keywords: "tiling master main stack ratio",
            },
            Setting {
                section: "tiling",
                key: "terminal",
                title: "Terminal",
                help: "What Win+Enter opens",
                control: Control::Text { placeholder: "wt.exe" },
                keywords: "tiling terminal shell console win enter",
            },
        ],
    },
    Group {
        title: "Touchpad gestures",
        settings: &[
            toggle(
                "gestures",
                "enabled",
                "Three- and four-finger gestures",
                "Swipes and taps on a precision touchpad",
                "touchpad gestures swipe tap fingers trackpad",
            ),
            gesture("three_up", "Three fingers up"),
            gesture("three_down", "Three fingers down"),
            gesture("three_left", "Three fingers left"),
            gesture("three_right", "Three fingers right"),
            gesture("three_tap", "Three-finger tap"),
            gesture("four_up", "Four fingers up"),
            gesture("four_down", "Four fingers down"),
            gesture("four_left", "Four fingers left"),
            gesture("four_right", "Four fingers right"),
            gesture("four_tap", "Four-finger tap"),
        ],
    },
];

/// One touchpad gesture's choice of action.
const fn gesture(key: &'static str, title: &'static str) -> Setting {
    choice("gestures", key, title, "What it does", crate::gestures::Action::CHOICES, "touchpad gesture swipe tap fingers trackpad")
}

const SURFACE: &[Group] = &[Group {
    title: "Touch",
    settings: &[
        choice(
            "surface",
            "mode",
            "Surface mode",
            "Larger and touch-first; Auto turns it on when a touch PC is in tablet posture",
            &[("auto", "Auto"), ("on", "On"), ("off", "Off")],
            "touch tablet 2-in-1 convertible finger big",
        ),
        Setting {
            section: "surface",
            key: "scale",
            title: "Size",
            help: "How much larger everything is in surface mode",
            control: Control::Slider { min: 1.0, max: 1.6, step: 0.05, int: false },
            keywords: "touch zoom bigger targets scale",
        },
        toggle(
            "surface",
            "collapse_taskbar",
            "Collapse the taskbar",
            "A thin bar while apps are open; tap it for the whole taskbar",
            "touch taskbar hide shrink tablet",
        ),
        toggle(
            "surface",
            "maximize_apps",
            "Open apps maximized",
            "Apps fill the screen when they open, as on a tablet",
            "touch tablet maximize full screen windows",
        ),
        toggle(
            "surface",
            "touch_keyboard",
            "Touch keyboard",
            "Show the touch keyboard when a text box is tapped",
            "touch keyboard type osk on-screen tablet",
        ),
    ],
}];

const NOTIFICATIONS: &[Group] = &[
    Group {
        title: "Notifications",
        settings: &[
            toggle(
                "quick",
                "notification_popups",
                "Pop-ups",
                "Show new notifications as they come (they always go to the list)",
                "toast banners",
            ),
            toggle(
                "quick",
                "hide_windows_popups",
                "Hide Windows' pop-ups",
                "Shell mode: hide what Windows' own shell still pops up (wexplorer draws its own)",
                "leftover system banners flyouts",
            ),
            toggle("quick", "week_numbers", "Week numbers", "ISO week numbers in the calendar", "calendar weeks"),
        ],
    },
    Group {
        title: "Quick settings",
        settings: &[
            toggle("quick", "media", "Media", "What's playing, with play and pause", "music player now playing"),
            toggle("quick", "osd", "Volume pop-up", "Show the level when the volume changes", "osd volume"),
            toggle(
                "quick",
                "media_keys",
                "Media keys",
                "Volume and media keys (nothing else handles them without explorer)",
                "keyboard keys volume",
            ),
        ],
    },
];

const ISLAND: &[Group] = &[
    Group {
        title: "The island",
        settings: &[
            toggle(
                "island",
                "enabled",
                "Island",
                "A pill that shows what is happening and grows to show more",
                "dynamic island pill activities",
            ),
            choice(
                "island",
                "placement",
                "Where",
                "Or drag the island to the top, the bottom or the taskbar",
                &[("top", "Top"), ("bottom", "Bottom"), ("taskbar", "Taskbar")],
                "position dock place",
            ),
            choice(
                "island",
                "idle",
                "With nothing to show",
                "Sliver: barely there until pointed at. Glance: the time, the weather and what is next. Live: glance, and everything that runs side by side",
                &[("auto", "Auto"), ("sliver", "Sliver"), ("glance", "Glance"), ("live", "Live"), ("hide", "Hide")],
                "idle empty hide glance sliver live status",
            ),
            choice(
                "island",
                "look",
                "Look",
                "Liquid: black glass lit by what plays. Frost: a light frosted pill. Capsules: one for each thing",
                &[("liquid", "Liquid"), ("frost", "Frost"), ("capsules", "Capsules")],
                "style design glass theme",
            ),
            toggle("island", "expand_on_hover", "Open on hover", "Pointing at the island opens it wide", "hover expand"),
            toggle(
                "island",
                "hide_full_screen",
                "Hide over full screen",
                "Out of the way of games, videos and presentations",
                "fullscreen games",
            ),
        ],
    },
    Group {
        title: "What it shows",
        settings: &[
            toggle("island", "media", "Now playing", "What plays, with its album art and controls", "music media player"),
            toggle("island", "osd", "Volume and brightness", "Instead of their pop-up", "osd volume brightness"),
            toggle(
                "island",
                "notifications",
                "Notifications",
                "New notifications arrive in the island instead of the corner",
                "toasts notifications",
            ),
            toggle("island", "timers", "Timers and focus", "Focus, timers, the stopwatch and alarms", "timer stopwatch alarm focus"),
            toggle(
                "island",
                "activities",
                "Activities",
                "Copies, screen recording, microphone and camera in use, charging and Bluetooth",
                "copy record microphone camera privacy battery bluetooth",
            ),
        ],
    },
    Group {
        title: "Pages",
        settings: &[
            toggle(
                "island",
                "hub",
                "Pages",
                "A click on the glance opens pages: the shelf, the clipboard, the day and more. Scroll or click the icons to move between them",
                "hub pages shelf clipboard",
            ),
            choice(
                "island",
                "hub_layout",
                "Layout",
                "Tab row: icons along the top. Card deck: one card in front, the next peeking. Side rail: round buttons beside the page. Auto follows the look",
                &[("auto", "Auto"), ("tabs", "Tab row"), ("deck", "Card deck"), ("rail", "Side rail")],
                "hub style tabs deck rail",
            ),
            toggle("island", "page_shelf", "Shelf", "Files and snippets kept on the island", "hub page shelf files"),
            toggle("island", "page_clipboard", "Clipboard", "What you copied lately; click one to copy it again", "hub page clipboard history"),
            toggle("island", "page_day", "Day", "The sun's arc, sunset, the weather and what is next", "hub page day sun sunset"),
            toggle("island", "page_prayer", "Prayer times", "Today's prayer times and the next one, worked out on this PC", "hub page prayer salah adhan"),
            toggle("island", "page_playing", "Now playing", "What plays, with its controls", "hub page music media"),
            toggle("island", "page_focus", "Focus", "Focus sessions, timers and the stopwatch", "hub page focus timer stopwatch"),
            toggle("island", "page_devices", "Devices", "Bluetooth devices and batteries", "hub page bluetooth battery headphones"),
            toggle("island", "page_note", "Note", "A scratch note", "hub page note scratch"),
            toggle("island", "page_system", "System", "Processor, memory and network", "hub page cpu memory network"),
        ],
    },
    Group {
        title: "Drop files on it",
        settings: &[
            toggle(
                "island",
                "drops",
                "Drop targets",
                "Drag files to the island to keep them, share them, copy their path, move them, zip or convert them",
                "drag drop share zip move",
            ),
            choice(
                "island",
                "drop_layout",
                "Targets",
                "Four drops (Path and Tools open their own), two big halves and a row, or a fan of capsules. Auto follows the pages' layout",
                &[("auto", "Auto"), ("drops", "Four drops"), ("halves", "Halves and a row"), ("fan", "Fan")],
                "drop targets layout",
            ),
        ],
    },
    Group {
        title: "Prayer times",
        settings: &[
            choice(
                "island",
                "prayer_method",
                "Method",
                "The angles for Fajr and Isha",
                &[
                    ("mwl", "Muslim World League"),
                    ("isna", "ISNA (North America)"),
                    ("egypt", "Egyptian General Authority"),
                    ("makkah", "Umm al-Qura, Makkah"),
                    ("karachi", "Karachi"),
                    ("tehran", "Tehran"),
                    ("jafari", "Jafari"),
                    ("gulf", "Gulf region"),
                    ("kuwait", "Kuwait"),
                    ("qatar", "Qatar"),
                    ("singapore", "Singapore"),
                    ("turkey", "Diyanet (Turkey)"),
                    ("france", "UOIF (France)"),
                    ("russia", "Russia"),
                ],
                "prayer method calculation fajr isha",
            ),
            choice("island", "prayer_asr", "Asr", "When Asr begins", &[("standard", "Standard"), ("hanafi", "Hanafi")], "prayer asr hanafi"),
            choice(
                "island",
                "prayer_high_lat",
                "High latitudes",
                "Where the sun doesn't sink far enough in summer",
                &[("angle", "By the angle"), ("middle", "Middle of the night"), ("seventh", "A seventh of the night"), ("none", "None")],
                "prayer high latitude",
            ),
            Setting {
                section: "island",
                key: "prayer_place",
                title: "Place",
                help: "Latitude and longitude; empty: the weather's place",
                control: Control::Text { placeholder: "e.g. 30.04, 31.24" },
                keywords: "prayer location coordinates",
            },
            Setting {
                section: "island",
                key: "prayer_adjust",
                title: "Adjust",
                help: "Minutes to add to a time, to match your mosque",
                control: Control::Text { placeholder: "e.g. fajr 2, isha -1" },
                keywords: "prayer adjust minutes offset",
            },
            toggle("island", "prayer_banner", "Banner at prayer time", "The island tells you when each prayer's time comes", "prayer banner reminder"),
            Setting {
                section: "island",
                key: "prayer_remind",
                title: "Heads-up before",
                help: "Minutes before each prayer; 0 for none",
                control: Control::Slider { min: 0.0, max: 30.0, step: 5.0, int: true },
                keywords: "prayer reminder before",
            },
            choice(
                "island",
                "prayer_sound",
                "Sound",
                "What plays with the banner",
                &[("off", "None"), ("chime", "A chime"), ("file", "A sound file")],
                "prayer sound adhan",
            ),
            Setting {
                section: "island",
                key: "prayer_sound_file",
                title: "Sound file",
                help: "A .wav or .mp3, such as a recorded call to prayer",
                control: Control::Text { placeholder: "e.g. C:\\Users\\you\\Music\\adhan.mp3" },
                keywords: "prayer sound file adhan",
            },
        ],
    },
    Group {
        title: "Alarms",
        settings: &[Setting {
            section: "island",
            key: "alarms",
            title: "Alarms",
            help: "Times, separated by semicolons; or type \"alarm 7:30\" in the Alt+Space palette",
            control: Control::Text { placeholder: "e.g. 6:45 weekdays Work; 9:00 weekends" },
            keywords: "alarm wake clock",
        }],
    },
];

const WIDGETS: &[Group] = &[
    Group {
        title: "Where",
        settings: &[
            Setting {
                section: "widgets",
                key: "desktop_columns",
                title: "Desktop columns",
                help: "How wide the desktop's widgets are; the icons get the rest",
                control: Control::Slider { min: 2.0, max: 4.0, step: 1.0, int: true },
                keywords: "width board size",
            },
            toggle("widgets", "panel", "Widgets panel", "Win+W opens a panel of widgets over your windows", "board win+w panel"),
        ],
    },
    Group {
        title: "What they show",
        settings: &[
            Setting {
                section: "widgets",
                key: "clocks",
                title: "World clocks",
                help: "Cities, separated by semicolons",
                control: Control::Text { placeholder: "e.g. London; New York; Tokyo" },
                keywords: "time zone city clocks",
            },
            Setting {
                section: "widgets",
                key: "calendars",
                title: "Calendar links",
                help: "Your calendars' .ics addresses, for the agenda",
                control: Control::Text { placeholder: "https://calendar.google.com/calendar/ical/…/basic.ics" },
                keywords: "agenda events ics ical google outlook icloud",
            },
            toggle(
                "widgets",
                "windows_calendar",
                "Windows calendars",
                "Also the calendars of Windows' own accounts, when Windows allows",
                "agenda events outlook",
            ),
            Setting {
                section: "widgets",
                key: "photos",
                title: "Photo frame folder",
                help: "Empty: your Pictures folder",
                control: Control::Text { placeholder: "e.g. C:\\Users\\you\\Pictures\\Holidays" },
                keywords: "pictures images slideshow",
            },
        ],
    },
];

const WEATHER: &[Group] = &[Group {
    title: "Weather",
    settings: &[
        toggle("weather", "enabled", "Weather", "On the taskbar and the desktop, from api.open-meteo.com", "forecast temperature"),
        Setting {
            section: "weather",
            key: "city",
            title: "City",
            help: "Empty: Windows' location, if location services allow it",
            control: Control::Text { placeholder: "e.g. Lisbon or Paris, France" },
            keywords: "location place town",
        },
        choice(
            "weather",
            "units",
            "Units",
            "Temperatures in",
            &[("celsius", "Celsius"), ("fahrenheit", "Fahrenheit")],
            "temperature degrees",
        ),
    ],
}];

const ACCESSIBILITY: &[Group] = &[Group {
    title: "Seeing",
    settings: &[
        choice(
            "accessibility",
            "animations",
            "Animations",
            "Auto follows Windows' Animation effects",
            &[("auto", "Auto"), ("on", "On"), ("off", "Off")],
            "motion reduce movement",
        ),
        choice(
            "accessibility",
            "high_contrast",
            "High contrast",
            "Draw with the contrast theme's colours",
            &[("auto", "Auto"), ("on", "On"), ("off", "Off")],
            "contrast colours",
        ),
        choice(
            "accessibility",
            "direction",
            "Direction",
            "Right to left mirrors the taskbar, menus and Start",
            &[("auto", "Auto"), ("ltr", "Left to right"), ("rtl", "Right to left")],
            "rtl arabic hebrew",
        ),
    ],
}];

/// The language choices: Windows' own, then each language in itself.
const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Windows' language"),
    ("en", "English"),
    ("ar", "العربية"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("zh-Hans", "简体中文"),
    ("ja", "日本語"),
    ("pt", "Português"),
];

const SHELL: &[Group] = &[
    Group {
        title: "Shell",
        settings: &[
            choice(
                "shell",
                "language",
                "Language",
                "What wexplorer shows its words in; dates and numbers follow Windows' region settings",
                LANGUAGES,
                "language translation locale display",
            ),
            toggle("shell", "hotkeys", "Shortcuts", "Win+R, Win+E and the others, when explorer is not running", "hotkeys keyboard"),
            toggle(
                "shell",
                "run_startup_apps",
                "Startup apps",
                "Run the apps that start with Windows, once per sign-in",
                "autorun startup",
            ),
            toggle("shell", "active_setup", "Per-user setup", "The setup steps installed apps register for each user", "active setup"),
            toggle(
                "shell",
                "app_host",
                "Store apps",
                "Start Windows' Store-app host so Settings and Store apps open without explorer",
                "uwp store host",
            ),
        ],
    },
    Group {
        title: "Lock screen",
        settings: &[
            toggle(
                "lock",
                "enabled",
                "wexplorer's lock screen",
                "Shown when you lock this PC, if wexplorer is installed for everyone; Windows' own sign-in is always one tap away",
                "lock screen sign in password curtain",
            ),
            toggle("lock", "media", "Media on the lock screen", "What's playing, with its controls", "lock screen music media"),
            toggle(
                "lock",
                "notifications",
                "Notifications on the lock screen",
                "Only which apps have something waiting, and how many",
                "lock screen notifications privacy",
            ),
            toggle("lock", "status", "Battery and network on the lock screen", "", "lock screen battery network wifi"),
            toggle(
                "lock",
                "pin_first",
                "Start with the PIN",
                "Open on Windows' PIN box when you have a PIN; the password is one tap away",
                "lock screen pin hello",
            ),
        ],
    },
    Group {
        title: "Tools",
        settings: &[
            toggle(
                "tools",
                "hotkeys",
                "Tool shortcuts",
                "Win+Shift+C colour picker, Win+Shift+M ruler, Win+Shift+T text from screen, Win+Ctrl+T keep on top",
                "colour color picker ruler measure ocr shortcuts",
            ),
            choice(
                "tools",
                "color_format",
                "Colour format",
                "How the colour picker copies a colour",
                &[("hex", "HEX"), ("rgb", "RGB"), ("hsl", "HSL")],
                "colour color picker hex rgb hsl",
            ),
            toggle(
                "tools",
                "awake_screen",
                "Keep awake keeps the screen on",
                "While keep awake is on, the screen doesn't turn off either",
                "keep awake coffee caffeine sleep screen display",
            ),
            toggle(
                "tools",
                "shelf_shake",
                "Shake to open the drop shelf",
                "Shake the pointer while dragging files to park them on the shelf",
                "drop shelf shake drag park files",
            ),
            toggle(
                "tools",
                "shelf_edge",
                "Screen edge opens the drop shelf",
                "Drag files into the right edge of the screen to open the shelf",
                "drop shelf edge drag park files",
            ),
            toggle("tools", "palette", "Command palette", "Alt+Space opens the command palette", "palette alt space launcher"),
            toggle("tools", "web_search", "Web search in the palette", "Offer a web search for what you type", "palette web google search"),
        ],
    },
    Group {
        title: "Menus",
        settings: &[toggle(
            "shell",
            "shell_extensions",
            "Other apps' menu entries",
            "Entries apps add to right-click menus (they run in a separate process)",
            "context menu extensions",
        )],
    },
];

pub const PAGES: &[Page] = &[
    Page { id: PageId::Home, title: "Home", subtitle: "Your PC at a glance", icon: symbols::HOME, tint: tint::BLUE, groups: &[] },
    Page {
        id: PageId::Personalization,
        title: "Personalization",
        subtitle: "Colours, glass and the desktop",
        icon: symbols::PALETTE,
        tint: tint::RED,
        groups: PERSONALIZATION,
    },
    Page {
        id: PageId::Taskbar,
        title: "Taskbar",
        subtitle: "Style, buttons and monitors",
        icon: symbols::DOCK_TO_BOTTOM,
        tint: tint::TEAL,
        groups: TASKBAR,
    },
    Page {
        id: PageId::Start,
        title: "Start",
        subtitle: "Pinned apps and recent files",
        icon: symbols::APPS,
        tint: tint::ORANGE,
        groups: START,
    },
    Page {
        id: PageId::Widgets,
        title: "Widgets",
        subtitle: "The desktop's widgets and the Win+W panel",
        icon: symbols::WIDGETS,
        tint: tint::TEAL,
        groups: WIDGETS,
    },
    Page {
        id: PageId::Island,
        title: "Island",
        subtitle: "What is happening, in a pill that grows",
        icon: symbols::DYNAMIC_FEED,
        tint: tint::BLUE,
        groups: ISLAND,
    },
    Page { id: PageId::Files, title: "Files", subtitle: "How folders open", icon: symbols::FOLDER, tint: tint::YELLOW, groups: FILES },
    Page {
        id: PageId::Multitasking,
        title: "Multitasking",
        subtitle: "Switching, desktops and snapping",
        icon: symbols::VIEW_CAROUSEL,
        tint: tint::BLUE,
        groups: MULTITASKING,
    },
    Page {
        id: PageId::Surface,
        title: "Surface mode",
        subtitle: "Touch, tablets and 2-in-1s",
        icon: symbols::TOUCH_APP,
        tint: tint::GREEN,
        groups: SURFACE,
    },
    Page {
        id: PageId::Notifications,
        title: "Notifications",
        subtitle: "Pop-ups, the calendar and quick settings",
        icon: symbols::NOTIFICATIONS,
        tint: tint::RED,
        groups: NOTIFICATIONS,
    },
    Page {
        id: PageId::Weather,
        title: "Weather",
        subtitle: "Where and in what units",
        icon: symbols::PARTLY_CLOUDY_DAY,
        tint: tint::YELLOW,
        groups: WEATHER,
    },
    Page {
        id: PageId::Accessibility,
        title: "Accessibility",
        subtitle: "Motion, contrast and direction",
        icon: symbols::ACCESSIBILITY_NEW,
        tint: tint::GREEN,
        groups: ACCESSIBILITY,
    },
    Page {
        id: PageId::Shell,
        title: "Shell",
        subtitle: "What wexplorer takes over from explorer",
        icon: symbols::TERMINAL,
        tint: tint::TEAL,
        groups: SHELL,
    },
    Page {
        id: PageId::Compatibility,
        title: "Windows compatibility",
        subtitle: "Features built on parts of Windows that updates can change",
        icon: symbols::SHIELD,
        tint: tint::BLUE,
        groups: &[],
    },
    Page {
        id: PageId::Windows,
        title: "Windows settings",
        subtitle: "Pages of Windows' own Settings app",
        icon: symbols::OPEN_IN_NEW,
        tint: tint::ORANGE,
        groups: &[],
    },
];

pub const LINKS: &[Link] = &[
    Link {
        title: "Bluetooth & devices",
        help: "Pair, printers, mouse",
        uri: "ms-settings:bluetooth",
        icon: symbols::BLUETOOTH,
        tint: tint::BLUE,
        keywords: "pair printer mouse keyboard",
    },
    Link {
        title: "Network & internet",
        help: "Wi-Fi, Ethernet, VPN",
        uri: "ms-settings:network",
        icon: symbols::WIFI,
        tint: tint::GREEN,
        keywords: "wifi ethernet vpn proxy",
    },
    Link {
        title: "Display",
        help: "Resolution, scale, HDR",
        uri: "ms-settings:display",
        icon: symbols::MONITOR,
        tint: tint::YELLOW,
        keywords: "screen resolution scale",
    },
    Link {
        title: "Sound",
        help: "Output, input, volume",
        uri: "ms-settings:sound",
        icon: symbols::VOLUME_UP,
        tint: tint::RED,
        keywords: "speakers microphone audio",
    },
    Link {
        title: "Power & battery",
        help: "Sleep, power mode",
        uri: "ms-settings:powersleep",
        icon: symbols::BATTERY_FULL,
        tint: tint::TEAL,
        keywords: "sleep energy battery saver",
    },
    Link {
        title: "Storage",
        help: "Space, cleanup",
        uri: "ms-settings:storagesense",
        icon: symbols::STORAGE,
        tint: tint::ORANGE,
        keywords: "disk space cleanup",
    },
    Link {
        title: "Apps",
        help: "Installed apps, defaults",
        uri: "ms-settings:appsfeatures",
        icon: symbols::APPS,
        tint: tint::ORANGE,
        keywords: "uninstall default programs",
    },
    Link {
        title: "Accounts",
        help: "Your info, sign-in",
        uri: "ms-settings:yourinfo",
        icon: symbols::ACCOUNT_CIRCLE,
        tint: tint::YELLOW,
        keywords: "user password sign in",
    },
    Link {
        title: "Time & language",
        help: "Date, region, typing",
        uri: "ms-settings:dateandtime",
        icon: symbols::SCHEDULE,
        tint: tint::BLUE,
        keywords: "clock region keyboard language",
    },
    Link {
        title: "Gaming",
        help: "Game Bar, captures",
        uri: "ms-settings:gaming-gamebar",
        icon: symbols::SPORTS_ESPORTS,
        tint: tint::BLUE,
        keywords: "game bar xbox",
    },
    Link {
        title: "Privacy & security",
        help: "Permissions, Defender",
        uri: "ms-settings:privacy",
        icon: symbols::SHIELD,
        tint: tint::GREEN,
        keywords: "location camera microphone defender",
    },
    Link {
        title: "Windows Update",
        help: "Updates, history",
        uri: "ms-settings:windowsupdate",
        icon: symbols::SYNC,
        tint: tint::RED,
        keywords: "update upgrade patch",
    },
];

/// Fixed colours the home page offers besides the wallpaper's.
pub const SEEDS: [(&str, &str); 4] = [("Raspberry", "#9C4A5A"), ("Forest", "#3C6E3A"), ("Sunflower", "#E3B53B"), ("Indigo", "#4F5BD5")];

pub fn page(id: PageId) -> &'static Page {
    PAGES.iter().find(|p| p.id == id).unwrap_or(&PAGES[0])
}

/// Every setting, with its page.
pub fn all() -> impl Iterator<Item = (&'static Page, &'static Setting)> {
    PAGES.iter().flat_map(|p| p.groups.iter().flat_map(move |g| g.settings.iter().map(move |s| (p, s))))
}

/// A setting by `"section.key"`.
pub fn find(path: &str) -> Option<&'static Setting> {
    all().map(|(_, s)| s).find(|s| s.path() == path)
}

impl Setting {
    /// `"section.key"`.
    pub fn path(&self) -> String {
        format!("{}.{}", self.section, self.key)
    }
}

/// A setting's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Str(String),
    Num(f64),
}

impl Value {
    pub fn as_bool(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    pub fn as_str(&self) -> &str {
        match self {
            Value::Str(s) => s,
            _ => "",
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            _ => 0.0,
        }
    }
}

/// The config as a TOML table (to read settings from by name).
/// A config's values as a table (see [`table`]).
pub type Table = toml::Table;

pub fn table(cfg: &Config) -> toml::Table {
    toml::Table::try_from(cfg).unwrap_or_default()
}

/// The value of `s` in `t` (from [`table`]).
pub fn value(t: &toml::Table, s: &Setting) -> Option<Value> {
    // A dotted section ("taskbar.meters") is a table inside a table.
    let mut table = t;
    for part in s.section.split('.') {
        table = table.get(part)?.as_table()?;
    }
    let v = table.get(s.key)?;
    Some(match v {
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::String(x) => Value::Str(x.clone()),
        toml::Value::Integer(i) => Value::Num(*i as f64),
        toml::Value::Float(f) => Value::Num(*f),
        _ => return None,
    })
}

/// `v` as it is written in the file.
pub fn literal(s: &Setting, v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Str(x) => toml::Value::String(x.clone()).to_string(),
        Value::Num(n) => match s.control {
            Control::Slider { int: true, .. } => format!("{}", n.round() as i64),
            _ => {
                let r = (n * 100.0).round() / 100.0;
                if r.fract() == 0.0 {
                    format!("{r:.1}")
                } else {
                    format!("{r}")
                }
            }
        },
    }
}

/// The config file `text` with `s` set to `v`.
pub fn edit(text: &str, s: &Setting, v: &Value) -> String {
    match (s.control, v) {
        // No colour: back to the scheme's.
        (Control::Color(_), Value::Str(x)) if x.is_empty() => config::unset_value(text, s.section, s.key),
        _ => config::set_value(text, s.section, s.key, &literal(s, v)),
    }
}

/// Which of `swatches` the colour `hex` is ("" or none: the first); a
/// colour of none of them counts as none.
pub fn swatch_index(swatches: &[(&str, &str)], hex: &str) -> usize {
    let want = hex.trim().to_ascii_uppercase();
    let want = want.get(..7).unwrap_or(&want);
    swatches.iter().position(|(h, _)| !h.is_empty() && h.eq_ignore_ascii_case(want)).unwrap_or(0)
}

/// The value a setting has in the file, or none when the line is not there
/// (it follows the default): what a reset button shows for.
pub fn is_set(cfg: &Config, s: &Setting) -> bool {
    cfg.explicit.has(&s.path())
}

/// Back to the default: the setting's line commented out.
pub fn reset(text: &str, s: &Setting) -> String {
    config::unset_value(text, s.section, s.key)
}

/// A slider's value snapped to its steps and range.
pub fn snap(c: Control, v: f64) -> f64 {
    match c {
        Control::Slider { min, max, step, .. } => {
            let (min, max, step) = (min as f64, max as f64, step.max(1e-6) as f64);
            let k = ((v.clamp(min, max) - min) / step).round();
            // Steps given as f32 (0.05) are not exact in f64: keep six places.
            (((min + k * step) * 1e6).round() / 1e6).clamp(min, max)
        }
        _ => v,
    }
}

/// Where a slider's value sits along it, 0..1.
pub fn fraction(c: Control, v: f64) -> f32 {
    match c {
        Control::Slider { min, max, .. } if max > min => ((v as f32 - min) / (max - min)).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// How a value reads ("Vibrant", "On", "0.75", "5").
pub fn shown(s: &Setting, v: &Value) -> String {
    match (s.control, v) {
        (Control::Toggle, Value::Bool(b)) => if *b { "On" } else { "Off" }.into(),
        (Control::Choice(opts), Value::Str(x)) => opts.iter().find(|o| o.0 == x).map_or(x.clone(), |o| o.1.into()),
        (Control::Color(opts), Value::Str(x)) => opts.get(swatch_index(opts, x)).map_or(x.clone(), |o| o.1.into()),
        (Control::Slider { int: true, .. }, Value::Num(n)) => format!("{}", n.round() as i64),
        (Control::Slider { .. }, Value::Num(n)) => format!("{}%", (n * 100.0).round() as i64),
        (_, Value::Str(x)) => x.clone(),
        _ => String::new(),
    }
}

/// What search found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Found {
    Setting(&'static Page, &'static Setting),
    Link(&'static Link),
}

/// Settings and Windows pages matching every word of `query`.
pub fn search(query: &str) -> Vec<Found> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let matches = |hay: String| {
        let hay = hay.to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    let mut out: Vec<Found> = all()
        .filter(|(p, s)| {
            let opts = match s.control {
                Control::Choice(o) | Control::Color(o) => o.iter().map(|o| o.1).collect::<Vec<_>>().join(" "),
                _ => String::new(),
            };
            let tr = crate::i18n::tr;
            let own = format!("{} {} {}", tr(p.title), tr(s.title), tr(s.help));
            matches(format!("{} {} {} {} {} {} {own}", p.title, s.title, s.help, s.keywords, s.key, opts))
        })
        .map(|(p, s)| Found::Setting(p, s))
        .collect();
    out.extend(
        LINKS
            .iter()
            .filter(|l| {
                matches(format!("{} {} {} windows {} {}", l.title, l.help, l.keywords, crate::i18n::tr(l.title), crate::i18n::tr(l.help)))
            })
            .map(Found::Link),
    );
    out
}

/// Every string the Settings window shows from this model, for the
/// translation tables (M27). The language names are shown in themselves.
pub fn strings() -> Vec<&'static str> {
    let mut out = Vec::new();
    for p in PAGES {
        out.extend([p.title, p.subtitle]);
        for g in p.groups {
            out.push(g.title);
            for st in g.settings {
                out.extend([st.title, st.help]);
                match st.control {
                    Control::Choice(o) if st.key == "language" => out.push(o[0].1),
                    Control::Choice(_) if st.key == "font_family" => {}
                    Control::Choice(o) | Control::Color(o) => out.extend(o.iter().map(|o| o.1)),
                    Control::Text { placeholder } => out.push(placeholder),
                    _ => {}
                }
            }
        }
    }
    for l in LINKS {
        out.extend([l.title, l.help]);
    }
    out.retain(|s| s.chars().any(|c| c.is_alphabetic()));
    out
}

// ---- Layout ----

/// A row's height without stacked controls.
pub const ROW_H: f32 = 64.0;
/// A choice chip's height.
pub const CHIP_H: f32 = 36.0;
pub const CHIP_GAP: f32 = 8.0;
/// A group card's padding and heading.
pub const CARD_PAD: f32 = 20.0;
pub const CARD_HEAD: f32 = 40.0;
pub const CARD_GAP: f32 = 16.0;
pub const TOGGLE_W: f32 = 52.0;
pub const TOGGLE_H: f32 = 32.0;
pub const SLIDER_W: f32 = 240.0;
pub const FIELD_W: f32 = 280.0;

/// A choice chip's width for its label (room for a check when chosen).
pub fn chip_w(label: &str) -> f32 {
    (40.0 + 18.0 + 7.4 * text_units(label)).round()
}

/// A string's width in average Latin letters: Chinese, Japanese and
/// Korean characters are about twice as wide.
pub fn text_units(s: &str) -> f32 {
    s.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 => 1.9,
            _ => 1.0,
        })
        .sum()
}

/// A choice's label as shown: translated, except the language names,
/// which are shown in themselves.
pub fn option_label(s: &Setting, o: &(&'static str, &'static str)) -> &'static str {
    if (s.key == "language" && o.0 != "auto") || s.key == "font_family" {
        o.1
    } else {
        crate::i18n::tr(o.1)
    }
}

/// A group of settings to lay out (a page's group, or search results).
#[derive(Debug, Clone)]
pub struct GroupRef {
    pub title: String,
    pub settings: Vec<&'static Setting>,
}

impl GroupRef {
    pub fn of(page: &Page) -> Vec<GroupRef> {
        page.groups.iter().map(|g| GroupRef { title: crate::i18n::tr(g.title).into(), settings: g.settings.iter().collect() }).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowLayout {
    pub group: usize,
    pub setting: &'static Setting,
    pub rect: Rect,
    /// Title and help.
    pub text: Rect,
    /// The toggle, slider or field; for a choice, the span of its chips.
    pub control: Rect,
    /// A choice's chips.
    pub chips: Vec<Rect>,
    /// The button that puts the setting back to its default (shown while
    /// the file sets it).
    pub reset: Rect,
}

/// The reset button's size.
pub const RESET_W: f32 = 32.0;

#[derive(Debug, Clone, PartialEq)]
pub struct GroupLayout {
    pub rect: Rect,
    pub title: Rect,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageLayout {
    pub groups: Vec<GroupLayout>,
    pub rows: Vec<RowLayout>,
    pub height: f32,
}

/// Cards of rows from y 0 in a column `width` wide. A control goes at the
/// right of its row while it fits beside the text, else under it (chips
/// wrap).
pub fn layout(groups: &[GroupRef], width: f32) -> PageLayout {
    let mut out = PageLayout::default();
    let mut y = 0.0;
    let inner_w = (width - 2.0 * CARD_PAD).max(80.0);
    let text_min = (inner_w * 0.42).clamp(160.0, 320.0);
    for (gi, g) in groups.iter().enumerate() {
        let top = y;
        let title = Rect::new(CARD_PAD, y + 16.0, inner_w, 24.0);
        y += CARD_HEAD + 8.0;
        for s in &g.settings {
            let x = CARD_PAD;
            let room = inner_w - text_min - 16.0;
            let (control, chips, h) = match s.control {
                Control::Toggle => (Rect::new(x + inner_w - TOGGLE_W, y + (ROW_H - TOGGLE_H) / 2.0, TOGGLE_W, TOGGLE_H), Vec::new(), ROW_H),
                Control::Slider { .. } if room >= SLIDER_W => {
                    (Rect::new(x + inner_w - SLIDER_W, y + (ROW_H - 32.0) / 2.0, SLIDER_W, 32.0), Vec::new(), ROW_H)
                }
                Control::Slider { .. } => (Rect::new(x, y + ROW_H - 6.0, inner_w, 32.0), Vec::new(), ROW_H + 34.0),
                Control::Text { .. } if room >= FIELD_W => {
                    (Rect::new(x + inner_w - FIELD_W, y + (ROW_H - 40.0) / 2.0, FIELD_W, 40.0), Vec::new(), ROW_H)
                }
                Control::Text { .. } => (Rect::new(x, y + ROW_H - 6.0, inner_w, 40.0), Vec::new(), ROW_H + 42.0),
                Control::Choice(opts) | Control::Color(opts) => {
                    let swatches = matches!(s.control, Control::Color(_));
                    let widths: Vec<f32> =
                        opts.iter().map(|o| if swatches && !o.0.is_empty() { CHIP_H } else { chip_w(option_label(s, o)) }).collect();
                    let total = widths.iter().sum::<f32>() + CHIP_GAP * (widths.len().saturating_sub(1)) as f32;
                    if total <= room {
                        let mut cx = x + inner_w - total;
                        let cy = y + (ROW_H - CHIP_H) / 2.0;
                        let chips: Vec<Rect> = widths
                            .iter()
                            .map(|w| {
                                let r = Rect::new(cx, cy, *w, CHIP_H);
                                cx += w + CHIP_GAP;
                                r
                            })
                            .collect();
                        (Rect::new(x + inner_w - total, cy, total, CHIP_H), chips, ROW_H)
                    } else {
                        // Under the text, wrapping.
                        let (mut cx, mut cy) = (x, y + ROW_H - 8.0);
                        let mut chips = Vec::new();
                        for w in widths {
                            if cx > x && cx + w > x + inner_w {
                                cx = x;
                                cy += CHIP_H + CHIP_GAP;
                            }
                            chips.push(Rect::new(cx, cy, w, CHIP_H));
                            cx += w + CHIP_GAP;
                        }
                        let bottom = cy + CHIP_H;
                        let span = chips.iter().copied().reduce(|a, b| a.union(b)).unwrap_or_default();
                        (span, chips, bottom - y + 12.0)
                    }
                }
            };
            let beside = control.y < y + ROW_H - 10.0;
            // The reset button sits before the control, or at the end of
            // the text's line when the control is under it.
            // (A slider beside its text shows its value before it.)
            let label = if beside && matches!(s.control, Control::Slider { .. }) { 60.0 } else { 0.0 };
            let reset_x = if beside { control.x - label - RESET_W - 8.0 } else { x + inner_w - RESET_W };
            let reset = Rect::new(reset_x, y + (ROW_H - RESET_W) / 2.0, RESET_W, RESET_W);
            let text_w = (reset.x - x - 12.0).max(80.0);
            out.rows.push(RowLayout {
                group: gi,
                setting: s,
                rect: Rect::new(x - 8.0, y, inner_w + 16.0, h),
                text: Rect::new(x, y, text_w, ROW_H),
                control,
                chips,
                reset,
            });
            y += h;
        }
        y += CARD_PAD - 8.0;
        out.groups.push(GroupLayout { rect: Rect::new(0.0, top, width, y - top), title });
        y += CARD_GAP;
    }
    out.height = (y - CARD_GAP).max(0.0);
    out
}

/// Where the home page's cards go, from y 0 in a column `width` wide.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HomeLayout {
    /// The welcome card, on the first visits (zero once dismissed).
    pub welcome: Rect,
    /// This device.
    pub device: Rect,
    /// Windows Update.
    pub update: Rect,
    /// Display, sound, battery and storage.
    pub tiles: [Rect; 4],
    /// Dynamic colour.
    pub color: Rect,
    /// Wi-Fi.
    pub wifi: Rect,
    pub height: f32,
}

pub const HOME_GAP: f32 = 14.0;

/// The keys the welcome card teaches: (keys, what they open).
pub const WELCOME_KEYS: [(&str, &str); 6] = [
    ("Win", "Start"),
    ("Win+E", "Files"),
    ("Win+V", "Clipboard history"),
    ("Win+W", "Widgets"),
    ("Alt+Space", "Command palette"),
    ("Win+Tab", "Task view"),
];

/// The welcome card's key chips, in a card `card` (two or three columns).
pub fn welcome_keys(card: Rect) -> Vec<Rect> {
    let inner = Rect::new(card.x + 22.0, card.y + 78.0, card.w - 44.0, 0.0);
    let cols = if inner.w >= 600.0 { 3 } else { 2 };
    let (gx, gy, h) = (10.0, 8.0, 34.0);
    let w = (inner.w - gx * (cols - 1) as f32) / cols as f32;
    (0..WELCOME_KEYS.len())
        .map(|i| Rect::new(inner.x + (i % cols) as f32 * (w + gx), inner.y + (i / cols) as f32 * (h + gy), w, h))
        .collect()
}

/// The welcome card's buttons: Got it, Switch to Windows Explorer.
pub fn welcome_buttons(card: Rect) -> [Rect; 2] {
    let y = card.bottom() - 54.0;
    [Rect::new(card.x + 22.0, y, 104.0, 36.0), Rect::new(card.x + 136.0, y, 236.0, 36.0)]
}

/// The welcome card's height in a column `width` wide.
fn welcome_height(width: f32) -> f32 {
    let probe = welcome_keys(Rect::new(0.0, 0.0, width, 0.0));
    let keys_bottom = probe.last().map_or(78.0, |r| r.bottom());
    keys_bottom + 16.0 + 36.0 + 18.0
}

pub fn home_layout(width: f32, welcome: bool) -> HomeLayout {
    let g = HOME_GAP;
    let wide = width >= 560.0;
    let side = if wide { ((width - g) * 0.3).round() } else { width };
    let main = if wide { width - g - side } else { width };
    let welcome = if welcome { Rect::new(0.0, 0.0, width, welcome_height(width)) } else { Rect::default() };
    let mut y = if welcome.h > 0.0 { welcome.bottom() + g } else { 0.0 };
    let device = Rect::new(0.0, y, main, 144.0);
    let update = if wide { Rect::new(main + g, y, side, 144.0) } else { Rect::new(0.0, device.bottom() + g, width, 120.0) };
    y = update.bottom().max(device.bottom()) + g;
    let cols = if width >= 640.0 { 4 } else { 2 };
    let tw = (width - g * (cols - 1) as f32) / cols as f32;
    let th = 116.0;
    let mut tiles = [Rect::default(); 4];
    for (i, t) in tiles.iter_mut().enumerate() {
        let (c, r) = (i % cols, i / cols);
        *t = Rect::new(c as f32 * (tw + g), y + r as f32 * (th + g), tw, th);
    }
    y = tiles[3].bottom() + g;
    let color = Rect::new(0.0, y, main, 76.0);
    let wifi = if wide { Rect::new(main + g, y, side, 76.0) } else { Rect::new(0.0, color.bottom() + g, width, 76.0) };
    let height = wifi.bottom().max(color.bottom());
    HomeLayout { welcome, device, update, tiles, color, wifi, height }
}

/// `n` cells in columns at least `min_w` wide, `h` high.
pub fn grid(n: usize, width: f32, min_w: f32, h: f32) -> Vec<Rect> {
    let g = HOME_GAP;
    let cols = (((width + g) / (min_w + g)).floor() as usize).max(1);
    let w = (width - g * (cols - 1) as f32) / cols as f32;
    (0..n).map(|i| Rect::new((i % cols) as f32 * (w + g), (i / cols) as f32 * (h + g), w, h)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_CONFIG_TOML;

    fn default_table() -> toml::Table {
        table(&Config::default())
    }

    #[test]
    fn the_welcome_card_goes_first_and_holds_its_keys() {
        use crate::geom::Point;
        for w in [420.0, 700.0, 980.0] {
            let plain = home_layout(w, false);
            let l = home_layout(w, true);
            assert_eq!(plain.welcome, Rect::default());
            assert!(l.welcome.h > 0.0 && l.device.y > l.welcome.bottom(), "{w}");
            assert!((l.height - plain.height - (l.welcome.h + HOME_GAP)).abs() < 0.01, "{w}");
            let keys = welcome_keys(l.welcome);
            let [a, b] = welcome_buttons(l.welcome);
            assert!(keys.iter().all(|k| l.welcome.contains(Point::new(k.right() - 0.5, k.bottom() - 0.5)) && k.bottom() < a.y), "{w}");
            assert!(a.right() < b.x && b.right() <= l.welcome.right() && b.bottom() < l.welcome.bottom(), "{w}");
        }
    }

    #[test]
    fn every_setting_is_in_the_config() {
        let t = default_table();
        for (p, s) in all() {
            if matches!(s.control, Control::Color(_)) {
                assert_eq!(value(&t, s), None, "{} has no colour by default", s.path());
                continue;
            }
            let v = value(&t, s).unwrap_or_else(|| panic!("{} ({}) is not in the config", s.path(), p.title));
            match (s.control, &v) {
                (Control::Toggle, Value::Bool(_)) | (Control::Slider { .. }, Value::Num(_)) | (Control::Text { .. }, Value::Str(_)) => {}
                (Control::Choice(opts), Value::Str(x)) => {
                    assert!(opts.iter().any(|o| o.0 == x), "{}: default {x} is not a choice", s.path())
                }
                _ => panic!("{}: {v:?} does not suit {:?}", s.path(), s.control),
            }
        }
        // Colours are left to the scheme by default.
        for (_, s) in all().filter(|(_, s)| matches!(s.control, Control::Color(_))) {
            let Control::Color(opts) = s.control else { unreachable!() };
            assert!(opts[0].0.is_empty() && opts[1..].iter().all(|o| crate::Color::parse(o.0).is_some()), "{}", s.path());
        }
        // Paths are unique.
        let mut paths: Vec<String> = all().map(|(_, s)| s.path()).collect();
        let n = paths.len();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), n);
    }

    #[test]
    fn every_value_can_be_written() {
        for (_, s) in all() {
            let values: Vec<Value> = match s.control {
                Control::Toggle => vec![Value::Bool(false), Value::Bool(true)],
                Control::Choice(opts) => opts.iter().map(|o| Value::Str(o.0.into())).collect(),
                Control::Slider { min, max, .. } => vec![Value::Num(min as f64), Value::Num(max as f64)],
                Control::Text { .. } => vec![Value::Str("Paris, \"France\"".into()), Value::Str(String::new())],
                Control::Color(opts) => opts.iter().map(|o| Value::Str(o.0.into())).collect(),
            };
            for v in values {
                let text = edit(DEFAULT_CONFIG_TOML, s, &v);
                let cfg = Config::from_toml(&text).unwrap_or_else(|e| panic!("{} = {}: {e}", s.path(), literal(s, &v)));
                let want = match (&v, s.control) {
                    (Value::Str(x), Control::Color(_)) if x.is_empty() => None,
                    _ => Some(v.clone()),
                };
                assert_eq!(value(&table(&cfg), s), want, "{} = {}", s.path(), literal(s, &v));
                // And back to the default.
                let back = Config::from_toml(&reset(&text, s)).unwrap();
                assert!(!is_set(&back, s), "{} reset", s.path());
            }
        }
    }

    #[test]
    fn literals() {
        let glass = find("theme.glass").unwrap();
        assert_eq!(literal(glass, &Value::Num(0.75)), "0.75");
        assert_eq!(literal(glass, &Value::Num(1.0)), "1.0");
        let cols = find("start.columns").unwrap();
        assert_eq!(literal(cols, &Value::Num(6.4)), "6");
        assert_eq!(snap(cols.control, 6.6), 7.0);
        assert_eq!(snap(glass.control, 0.33), 0.35);
        assert_eq!(snap(glass.control, 9.0), 1.0);
        assert!((fraction(cols.control, 3.0)).abs() < 1e-6 && (fraction(cols.control, 10.0) - 1.0).abs() < 1e-6);
        assert_eq!(shown(glass, &Value::Num(0.75)), "75%");
        assert_eq!(shown(&MODE, &Value::Str("dark".into())), "Dark");
        let quoted = literal(find("weather.city").unwrap(), &Value::Str("a\"b".into()));
        assert_eq!(format!("v = {quoted}").parse::<toml::Table>().unwrap()["v"].as_str(), Some("a\"b"));
    }

    #[test]
    fn search_finds_settings_and_windows_pages() {
        let paths = |q: &str| {
            search(q)
                .into_iter()
                .map(|f| match f {
                    Found::Setting(_, s) => s.path(),
                    Found::Link(l) => l.uri.into(),
                })
                .collect::<Vec<_>>()
        };
        assert!(paths("taskbar style").contains(&"taskbar.style".into()));
        assert!(paths("DARK").contains(&"theme.mode".into()));
        assert!(paths("vibrant").contains(&"theme.scheme".into()));
        assert!(paths("bluetooth").contains(&"ms-settings:bluetooth".into()));
        assert!(paths("alt tab").contains(&"switcher.alt_tab".into()));
        assert!(paths("").is_empty());
        assert!(paths("zzzz nothing").is_empty());
    }

    #[test]
    fn rows_fit_their_cards() {
        for w in [360.0, 520.0, 760.0, 1100.0] {
            for p in PAGES {
                let l = layout(&GroupRef::of(p), w);
                assert_eq!(l.rows.len(), p.groups.iter().map(|g| g.settings.len()).sum::<usize>());
                for r in &l.rows {
                    let card = &l.groups[r.group].rect;
                    assert!(r.rect.y >= card.y && r.rect.bottom() <= card.bottom() + 0.5, "{} at {w}", r.setting.path());
                    assert!(r.control.right() <= w - CARD_PAD + 0.5, "{} at {w}: {:?}", r.setting.path(), r.control);
                    for c in &r.chips {
                        assert!(c.x >= CARD_PAD - 0.5 && c.right() <= w - CARD_PAD + 0.5 && c.bottom() <= r.rect.bottom());
                    }
                    // Chips never overlap.
                    for (i, a) in r.chips.iter().enumerate() {
                        assert!(r.chips[i + 1..].iter().all(|b| !a.intersects(b)), "{} at {w}", r.setting.path());
                    }
                }
                // Cards do not overlap and the height covers them.
                for (i, a) in l.groups.iter().enumerate() {
                    assert!(l.groups[i + 1..].iter().all(|b| b.rect.y >= a.rect.bottom()));
                }
                assert!(l.groups.last().is_none_or(|g| (g.rect.bottom() - l.height).abs() < 0.5));
            }
        }
        // Narrow: the five colour styles wrap under the text.
        let l = layout(&GroupRef::of(page(PageId::Personalization)), 360.0);
        let scheme = l.rows.iter().find(|r| r.setting.key == "scheme").unwrap();
        assert!(scheme.chips[0].y > scheme.rect.y + 40.0);
        assert!(scheme.chips.iter().any(|c| c.y > scheme.chips[0].y));
        // Wide: beside it.
        let l = layout(&GroupRef::of(page(PageId::Personalization)), 1100.0);
        let mode = l.rows.iter().find(|r| r.setting.key == "mode").unwrap();
        assert_eq!(mode.rect.h, ROW_H);
    }

    #[test]
    fn home_cards_do_not_overlap() {
        for w in [400.0, 620.0, 900.0] {
            let h = home_layout(w, false);
            let mut all = vec![h.device, h.update, h.color, h.wifi];
            all.extend(h.tiles);
            for (i, a) in all.iter().enumerate() {
                assert!(a.right() <= w + 0.5, "{a:?} at {w}");
                assert!(all[i + 1..].iter().all(|b| !a.intersects(b)), "{a:?} at {w}");
            }
            assert!(all.iter().all(|r| r.bottom() <= h.height + 0.5));
        }
        let g = grid(12, 700.0, 200.0, 90.0);
        assert_eq!(g.len(), 12);
        assert!((g[1].x - g[0].right() - HOME_GAP).abs() < 0.5 && g[3].y > g[0].y);
    }

    #[test]
    fn pages_are_complete() {
        assert_eq!(PAGES[0].id, PageId::Home);
        assert!(PAGES.iter().all(|p| p.tint < 6));
        assert!(LINKS.iter().all(|l| l.uri.starts_with("ms-settings:")));
        assert_eq!(page(PageId::Weather).title, "Weather");
    }

    #[test]
    fn pages_have_slugs() {
        for p in PageId::ALL {
            assert_eq!(PageId::from_slug(p.slug()), Some(p));
            assert!(PAGES.iter().any(|x| x.id == p));
        }
        assert_eq!(PAGES.len(), PageId::ALL.len());
        assert_eq!(PageId::from_slug("Task"), Some(PageId::Taskbar));
        assert_eq!(PageId::from_slug("nope"), None);
        assert_eq!(PageId::from_slug(""), None);
    }
}
