//! The window: photos, the player and the music library, what the mouse and
//! the keyboard do, and the queue of what plays. Drawing is in `paint`,
//! which also records where each control is (`targets`) for clicks and
//! UI Automation.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wex_core::i18n::{tr, tr_fmt};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::a11y::Role;
use wex_core::config::{Config, Theme};
use wex_core::geom::PxRect;
use wex_core::media::edit::{frac_ratio, Aspect, Crop, Edits, Handle};
use wex_core::media::library::{sort_key, Album, Group, Library, SongSort};
use wex_core::media::queue::{Queue, Repeat};
use wex_core::media::subs::{self, Cue};
use wex_core::media::view::Viewport;
use wex_core::media::{self as media, kind, Kind};
use wex_core::motion::Tweens;
use wex_core::{Point, Rect};
use wex_win::gfx::{DecodedImage, Gfx, Surface, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, wide, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use crate::image::{self, Photo};
use crate::library::{self, ArtLoader, Event};
use crate::player::Player;
use crate::smtc::{self, Smtc};
use crate::theme;

pub const CLASS: &str = "WexMedia";
pub const PEEK_CLASS: &str = "WexMediaPeek";
const TIMER_CARET: usize = 1;
/// The height of the title bar (photos and the library) in DIPs.
pub const TOP_H: f32 = 48.0;
/// The library's rail width.
pub const RAIL_W: f32 = 220.0;
/// The now-playing bar's height.
pub const BAR_H: f32 = 88.0;
/// The photo editor's panel width.
pub const PANEL_W: f32 = 320.0;
/// The library's list row height.
pub const ROW_H: f32 = 52.0;
/// Largest photo kept in memory, across.
const PHOTO_MAX: u32 = 8192;
/// The editor previews at most this size.
const EDIT_PREVIEW: u32 = 1600;

/// `WM_COPYDATA` kinds.
pub const COPY_OPEN: usize = 1;
pub const COPY_PEEK: usize = 2;

pub fn now() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// What the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Photo,
    Player,
    Library,
}

/// The library's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibView {
    Songs,
    Albums,
    Artists,
    Genres,
    Playlists,
    Recent,
    Queue,
    YouTube,
    Spotify,
    Downloads,
    Accounts,
}

impl LibView {
    pub const ALL: [LibView; 11] = [
        LibView::Songs,
        LibView::Albums,
        LibView::Artists,
        LibView::Genres,
        LibView::Playlists,
        LibView::Recent,
        LibView::Queue,
        LibView::YouTube,
        LibView::Spotify,
        LibView::Downloads,
        LibView::Accounts,
    ];
    /// The first online page in `ALL`.
    pub const FIRST_ONLINE: usize = 7;

    pub fn title(self) -> &'static str {
        match self {
            LibView::Songs => tr("Songs"),
            LibView::Albums => tr("Albums"),
            LibView::Artists => tr("Artists"),
            LibView::Genres => tr("Genres"),
            LibView::Playlists => tr("Playlists"),
            LibView::Recent => tr("Recently played"),
            LibView::Queue => tr("Now playing"),
            LibView::YouTube => "YouTube",
            LibView::Spotify => "Spotify",
            LibView::Downloads => "Downloads",
            LibView::Accounts => tr("Accounts"),
        }
    }

    pub fn icon(self) -> char {
        use wex_core::symbols as s;
        match self {
            LibView::Songs => s::MUSIC_NOTE,
            LibView::Albums => s::ALBUM,
            LibView::Artists => s::PERSON,
            LibView::Genres => s::GENRES,
            LibView::Playlists => s::QUEUE_MUSIC,
            LibView::Recent => s::HISTORY,
            LibView::Queue => s::PLAYLIST_PLAY,
            LibView::YouTube => s::SMART_DISPLAY,
            LibView::Spotify => s::SPEAKER,
            LibView::Downloads => s::DOWNLOAD,
            LibView::Accounts => s::ACCOUNT_CIRCLE,
        }
    }
}

/// A group opened from a library page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Album(usize),
    Artist(usize),
    Genre(usize),
    Playlist(usize),
}

/// A toolbar or control button's command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    ZoomIn,
    ZoomOut,
    Fit,
    RotateLeft,
    RotateRight,
    FlipH,
    FlipV,
    Edit,
    Delete,
    Info,
    Slideshow,
    OpenFolder,
    Save,
    SaveCopy,
    Cancel,
    Reset,
    Play,
    PrevTrack,
    NextTrack,
    Back10,
    Fwd10,
    Shuffle,
    Repeat,
    Mute,
    Speed,
    Subtitles,
    AudioTracks,
    Mini,
    Fullscreen,
    Library,
    PlayAll,
    ShuffleAll,
    NewPlaylist,
    DeletePlaylist,
    ClearQueue,
    NowPlaying,
    PeekOpen,
    Rescan,
}

/// What is under the mouse (and what a click does).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hit {
    #[default]
    None,
    Caption(u8),
    Tool(Tool),
    Prev,
    Next,
    Seek,
    Volume,
    Slider(u8),
    Aspect(u8),
    EditTab(u8),
    Crop(Handle),
    Nav(u8),
    Search,
    SearchClear,
    Row(usize),
    Card(usize),
    Back,
    Menu(usize),
    Dialog(u8),
    Canvas,
    On(crate::online::On),
}

/// A control drawn this frame: where it is, what it does, what it is called.
#[derive(Debug, Clone)]
pub struct Target {
    pub r: Rect,
    pub hit: Hit,
    pub label: String,
    pub role: Role,
    pub on: Option<bool>,
    pub range: Option<(f64, f64, f64)>,
}

/// A menu item's command.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Speed(f64),
    Sub(Option<i32>),
    ExtSub(usize),
    SubOff,
    Audio(i32),
    PlayNow(usize),
    PlayNext(usize),
    AddToQueue(usize),
    AddToPlaylist(usize, usize),
    NewPlaylistWith(usize),
    RemoveFromPlaylist(usize, usize),
    RemoveFromQueue(usize),
    OpenLocation(usize),
    /// YouTube: play at this height (0: sound only).
    Quality(u32),
    /// Spotify: move playback to this device.
    SpDevice(usize),
}

pub struct MenuEntry {
    pub label: String,
    pub cmd: Option<Cmd>,
    pub checked: bool,
}

pub struct Menu {
    pub items: Vec<MenuEntry>,
    pub rect: Rect,
    pub hover: Option<usize>,
}

pub const MENU_ROW: f32 = 36.0;

impl Menu {
    pub fn row_rect(&self, i: usize) -> Rect {
        Rect::new(self.rect.x + 6.0, self.rect.y + 6.0 + i as f32 * MENU_ROW, self.rect.w - 12.0, MENU_ROW)
    }
}

/// A small modal: a title, a text field, OK and Cancel (rename a playlist).
pub struct Dialog {
    pub title: String,
    pub field: TextBox,
    pub ok: String,
    pub playlist: Option<usize>,
}

pub struct EditState {
    pub edits: Edits,
    pub tab: u8,
    pub aspect: Aspect,
    /// The photo shrunk for previews (straight BGRA).
    pub base: (Vec<u8>, u32, u32),
    pub preview: Option<(ID2D1Bitmap1, u32, u32)>,
    pub stale: bool,
    pub drag: Option<(Handle, Point, Crop)>,
}

pub struct PhotoView {
    pub path: PathBuf,
    pub siblings: Vec<PathBuf>,
    pub at: usize,
    pub photo: Option<Photo>,
    pub bmp: Option<ID2D1Bitmap1>,
    pub view: Viewport,
    pub error: Option<String>,
    pub edit: Option<EditState>,
    pub info: bool,
    /// When the slideshow shows the next photo.
    pub slideshow: Option<f64>,
    /// An animated picture plays through the player.
    pub anim: Option<Player>,
    pub pan: Option<Point>,
}

/// The player's side of the window.
#[derive(Default)]
pub struct PlayerView {
    pub player: Option<Player>,
    pub bmp: Option<(ID2D1Bitmap1, u32, u32)>,
    pub art: Option<ID2D1Bitmap1>,
    pub cover: Option<Vec<u8>>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub frames: u64,
    /// Subtitle files beside the video: (label, cues).
    pub ext_subs: Vec<(String, Vec<Cue>)>,
    pub ext_sub: Option<usize>,
    pub sub_bmps: Vec<(f64, ID2D1Bitmap1)>,
    /// Controls show until then (video hides them while playing).
    pub controls_until: f64,
    /// Dragging the seek bar: where to.
    pub scrub: Option<f64>,
    pub error: Option<String>,
    pub last_timeline: f64,
}

/// What a Quick Look window shows.
pub enum PeekContent {
    Photo,
    Player,
    Pages(Vec<(ID2D1Bitmap1, u32, u32)>),
    Text(Vec<String>),
    Loading,
    Unsupported,
}

pub struct PeekState {
    pub owner: HWND,
    pub path: PathBuf,
    pub content: PeekContent,
    pub scroll: f32,
}

#[derive(Default)]
pub struct Stats {
    pub paints: u64,
    pub last_paint_ms: f64,
    /// Quick Look's arrow keys seen (when this window owns one).
    pub peek_navs: u32,
}

pub struct App {
    pub hwnd: HWND,
    pub surface: Surface,
    pub gfx: Rc<Gfx>,
    pub cfg_path: Option<PathBuf>,
    pub raw: Config,
    pub cfg: Config,
    pub theme: Theme,
    pub selftest: Option<PathBuf>,
    pub mode: Mode,
    /// Where Back from the player goes.
    pub came_from: Option<Mode>,
    pub photo: Option<PhotoView>,
    pub pv: PlayerView,
    pub queue: Queue<String>,
    pub lib: Library,
    pub lib_file: PathBuf,
    pub lib_dir: PathBuf,
    pub scanning: Option<(usize, usize)>,
    pub lib_view: LibView,
    pub detail: Option<Detail>,
    pub albums: Vec<Album>,
    pub artists: Vec<Group>,
    pub genres: Vec<Group>,
    pub songs: Vec<usize>,
    pub found: Option<Vec<usize>>,
    pub art: HashMap<String, Option<ID2D1Bitmap1>>,
    art_loader: Option<ArtLoader>,
    art_pending: HashSet<String>,
    pub search: TextBox,
    pub search_focus: bool,
    pub caret_on: bool,
    pub scroll: f32,
    pub hover: Hit,
    pub press: Option<Hit>,
    pub targets: Vec<Target>,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub snack: Option<(String, f64)>,
    pub mini: Option<(RECT, u32, u32)>,
    pub fullscreen: Option<(RECT, u32)>,
    pub volume: f32,
    pub muted: bool,
    pub smtc: Option<Smtc>,
    pub peek: Option<PeekState>,
    pub tweens: Tweens,
    pub stats: Stats,
    pub last_input: f64,
    pub focused: bool,
    pub online: crate::online::Online,
}

pub struct Options {
    pub files: Vec<PathBuf>,
    pub peek: Option<(PathBuf, HWND)>,
    pub config: Option<PathBuf>,
    pub selftest: Option<PathBuf>,
    pub music_dir: Option<PathBuf>,
}

fn text(theme: &Theme, size: f32) -> TextStyle {
    TextStyle::new(&theme.font_family, wex_core::design::ty::snap(size))
}

impl App {
    pub fn create(opts: &Options) -> Result<HWND, String> {
        let raw = theme::load(opts.config.as_deref());
        let (cfg, th) = theme::resolve(&raw);
        let gfx = Gfx::new().map_err(|e| format!("graphics: {e}"))?;
        let peek = opts.peek.is_some();
        let class = if peek { PEEK_CLASS } else { CLASS };
        window::register_class(&window::ClassSpec { name: class, wndproc: Some(wndproc), style: CS_DBLCLKS }).map_err(|e| e.to_string())?;
        let anchor = opts.peek.as_ref().map(|p| p.1).unwrap_or_else(|| unsafe { GetForegroundWindow() });
        let mon = window::monitor_of_window(anchor).or_else(window::primary_monitor).ok_or("no monitor")?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (dw, dh) = if peek { (880.0, 620.0) } else { (1200.0, 780.0) };
        let (w, h) = (((dw * scale) as i32).min(mon.work.width() - 40), ((dh * scale) as i32).min(mon.work.height() - 40));
        let left = mon.work.left + (mon.work.width() - w) / 2;
        let top = mon.work.top + (mon.work.height() - h) / 2;
        let (style, ex) = if peek {
            (WS_POPUP | WS_THICKFRAME, WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST)
        } else {
            (WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP)
        };
        let hwnd = window::create_window(&CreateSpec {
            class,
            title: if peek { tr("Quick Look") } else { tr("Media") },
            style,
            ex_style: ex,
            rect: PxRect::new(left, top, left + w, top + h),
            owner: None,
        })
        .map_err(|e| e.to_string())?;
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if peek {
            round_corners(hwnd);
        }
        let (cw, ch) = window::client_size(hwnd);
        let mut surface = Surface::new(&gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)).map_err(|e| e.to_string())?;
        surface.set_label("media");
        // Right to left (Arabic, or the setting): the whole window mirrored.
        // Pictures, video and the photo being edited stay the right way round.
        surface.set_mirror(cfg.theme.rtl);
        wex_win::backdrop::apply_window(hwnd, backdrop(&cfg), th.tokens.dark);
        let mut search = TextBox::new(text(&th, th.font_size + 0.5));
        let field_style = text(&th, th.font_size + 0.5);
        search.placeholder = tr("Search songs, artists, albums").into();
        let lib_file = library::library_file(opts.selftest.as_deref());
        let lib_dir = opts.music_dir.clone().unwrap_or_else(|| library::music_dir(&raw.media.music_folder));
        let mut queue = Queue::new().with_seed((now() * 1e9) as u64 ^ std::process::id() as u64);
        queue.repeat = match raw.media.repeat.as_str() {
            "all" => Repeat::All,
            "one" => Repeat::One,
            _ => Repeat::Off,
        };
        queue.set_shuffle(raw.media.shuffle);
        let app = App {
            hwnd,
            surface,
            gfx,
            cfg_path: opts.config.clone(),
            volume: raw.media.volume.clamp(0.0, 1.0),
            muted: raw.media.muted,
            raw,
            cfg,
            theme: th,
            selftest: opts.selftest.clone(),
            mode: Mode::Library,
            came_from: None,
            photo: None,
            pv: PlayerView::default(),
            queue,
            lib: Library::default(),
            lib_file,
            lib_dir,
            scanning: None,
            lib_view: LibView::Songs,
            detail: None,
            albums: Vec::new(),
            artists: Vec::new(),
            genres: Vec::new(),
            songs: Vec::new(),
            found: None,
            art: HashMap::new(),
            art_loader: None,
            art_pending: HashSet::new(),
            search,
            search_focus: false,
            caret_on: true,
            scroll: 0.0,
            hover: Hit::None,
            press: None,
            targets: Vec::new(),
            menu: None,
            dialog: None,
            snack: None,
            mini: None,
            fullscreen: None,
            smtc: None,
            peek: opts.peek.as_ref().map(|(p, o)| PeekState { owner: *o, path: p.clone(), content: PeekContent::Loading, scroll: 0.0 }),
            tweens: Tweens::default(),
            stats: Stats::default(),
            last_input: now(),
            focused: true,
            online: crate::online::Online::new(crate::net::accounts_file(opts.selftest.as_deref()), field_style),
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| {
            if let Some(p) = a.peek.as_ref().map(|p| p.path.clone()) {
                a.peek_show(&p);
            } else {
                a.smtc = Smtc::new(hwnd);
                a.open(&opts.files);
            }
        });
        wex_win::uia::set_source(crate::access::tree);
        // Drawn before it shows: DWM opens it with its content.
        with(crate::paint::paint);
        window::show_drawn(hwnd, SW_SHOWNORMAL);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(hwnd)
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    pub fn size(&self) -> (f32, f32) {
        self.surface.size_dip()
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn is_peek(&self) -> bool {
        self.peek.is_some()
    }

    fn save_setting(&self, key: &str, value: &str) {
        if self.selftest.is_none() || self.cfg_path.is_some() {
            theme::save(self.cfg_path.as_deref(), key, value);
        }
    }

    pub fn snack(&mut self, text: impl Into<String>) {
        self.snack = Some((text.into(), now() + 3.0));
        self.invalidate();
    }

    // ---- Opening ----

    /// Opens what the command line (or another copy) names: photos in the
    /// viewer, videos and songs in the player, nothing: the library.
    pub fn open(&mut self, files: &[PathBuf]) {
        let files: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
        let Some(first) = files.first() else {
            self.show_library();
            return;
        };
        match kind(first) {
            Kind::Image => self.open_photo(first),
            Kind::Video | Kind::Audio => {
                let items: Vec<String> = files
                    .iter()
                    .filter(|f| matches!(kind(f), Kind::Video | Kind::Audio))
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                self.queue.set(items, 0);
                self.came_from = None;
                self.play_current(true);
                self.mode = Mode::Player;
                self.ensure_library();
            }
            _ => self.show_library(),
        }
        self.invalidate();
    }

    pub fn show_library(&mut self) {
        self.mode = Mode::Library;
        self.ensure_library();
        self.set_title(tr("Music"));
        self.invalidate();
    }

    /// Loads the library (once) and rescans the folder in the background.
    fn ensure_library(&mut self) {
        if self.art_loader.is_some() {
            return;
        }
        self.art_loader = Some(ArtLoader::start(self.hwnd.0 as isize));
        self.lib = library::load_library(&self.lib_file);
        self.rebuild_lists();
        self.rescan();
    }

    pub fn rescan(&mut self) {
        if crate::ff::api().is_none() {
            return;
        }
        self.scanning = Some((0, 0));
        library::scan(self.hwnd.0 as isize, self.lib_dir.clone(), self.lib.clone(), self.lib_file.clone());
    }

    pub fn rebuild_lists(&mut self) {
        self.albums = self.lib.albums();
        self.artists = self.lib.artists();
        self.genres = self.lib.genres();
        self.songs = self.lib.songs(SongSort::Title);
        self.refilter();
    }

    pub fn refilter(&mut self) {
        if self.is_online_view() {
            // Online pages search when Enter is pressed.
            self.found = None;
            return;
        }
        let q = self.search.edit.text().trim().to_string();
        self.found = if q.is_empty() { None } else { Some(self.lib.search(&q)) };
        self.scroll = 0.0;
    }

    pub fn set_title(&self, t: &str) {
        let w = wide(t);
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(w.as_ptr()));
        }
    }

    // ---- Photos ----

    pub fn open_photo(&mut self, path: &Path) {
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let names: Vec<String> = std::fs::read_dir(&dir)
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        let cur = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (list, at) = media::siblings(&names, &cur, Kind::Image);
        let siblings: Vec<PathBuf> = list.iter().map(|n| dir.join(n)).collect();
        self.photo = Some(PhotoView {
            path: path.to_path_buf(),
            siblings,
            at,
            photo: None,
            bmp: None,
            view: Viewport::default(),
            error: None,
            edit: None,
            info: false,
            slideshow: None,
            anim: None,
            pan: None,
        });
        self.mode = Mode::Photo;
        self.load_photo();
    }

    fn load_photo(&mut self) {
        let Some(pv) = self.photo.as_mut() else { return };
        let path = pv.path.clone();
        pv.photo = None;
        pv.bmp = None;
        pv.anim = None;
        pv.error = None;
        pv.edit = None;
        pv.view = Viewport::default();
        let t0 = std::time::Instant::now();
        match image::load(&path, PHOTO_MAX) {
            Ok(photo) => {
                if photo.frames > 1 && crate::ff::api().is_some() {
                    // Animated: the player loops it.
                    pv.anim = Player::open(&path, 0.0, false, 0.0, true, (photo.w.max(64), photo.h.max(64))).ok();
                }
                pv.bmp = bitmap(&self.gfx, &photo.px, photo.w, photo.h);
                pv.photo = Some(photo);
            }
            Err(e) => pv.error = Some(tr_fmt("This photo can't be opened. {error}", &[("error", &e)])),
        }
        crate::log(&format!("photo {} in {:.0} ms", path.display(), t0.elapsed().as_secs_f64() * 1000.0));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.set_title(&tr_fmt("{name} - Photos", &[("name", &name)]));
        self.invalidate();
    }

    pub fn photo_step(&mut self, delta: i32) {
        let Some(pv) = self.photo.as_mut() else { return };
        if pv.siblings.len() < 2 || pv.edit.is_some() {
            return;
        }
        let n = pv.siblings.len() as i32;
        pv.at = ((pv.at as i32 + delta).rem_euclid(n)) as usize;
        pv.path = pv.siblings[pv.at].clone();
        self.load_photo();
    }

    /// The photo's area of the window.
    pub fn canvas(&self) -> Rect {
        let (w, h) = self.size();
        let editing = self.photo.as_ref().is_some_and(|p| p.edit.is_some());
        let info = self.photo.as_ref().is_some_and(|p| p.info);
        let right = if editing || info { PANEL_W } else { 0.0 };
        let top = if editing { TOP_H + 8.0 } else { 0.0 };
        Rect::new(0.0, top, (w - right).max(1.0), (h - top).max(1.0))
    }

    fn photo_size(&self) -> (f32, f32) {
        self.photo.as_ref().and_then(|p| p.photo.as_ref()).map(|p| (p.w as f32, p.h as f32)).unwrap_or((1.0, 1.0))
    }

    pub fn zoom(&mut self, up: bool) {
        let (w, h) = self.photo_size();
        let c = self.canvas();
        if let Some(pv) = self.photo.as_mut() {
            pv.view.step(w, h, c, up);
        }
        self.invalidate();
    }

    /// `p` in the photo canvas as it is seen: the photo is placed the right
    /// way round in a mirrored window.
    fn in_canvas(&self, p: Point) -> Point {
        if self.surface.mirrored() {
            let c = self.canvas();
            Point::new(2.0 * c.x + c.w - p.x, p.y)
        } else {
            p
        }
    }

    pub fn zoom_at(&mut self, factor: f32, at: Point) {
        let at = self.in_canvas(at);
        let (w, h) = self.photo_size();
        let c = self.canvas();
        if let Some(pv) = self.photo.as_mut() {
            pv.view.zoom_by(w, h, c, factor, at);
        }
        self.invalidate();
    }

    fn toggle_fit(&mut self, at: Point) {
        let at = self.in_canvas(at);
        let (w, h) = self.photo_size();
        let c = self.canvas();
        if let Some(pv) = self.photo.as_mut() {
            if pv.view.fit {
                pv.view.zoom_to(w, h, c, 1.0, at);
            } else {
                pv.view = Viewport::default();
            }
        }
        self.invalidate();
    }

    /// Turns the photo and saves it (as Windows' viewer does), when it can.
    fn quick_rotate(&mut self, clockwise: bool) {
        let Some(pv) = self.photo.as_mut() else { return };
        let Some(photo) = pv.photo.as_mut() else { return };
        let o = wex_core::media::edit::Orient::default().rotate(clockwise);
        let (px, w, h) = o.apply(&photo.px, photo.w, photo.h);
        photo.px = px;
        photo.w = w;
        photo.h = h;
        photo.source = (photo.source.1, photo.source.0);
        pv.bmp = bitmap(&self.gfx, &photo.px, w, h);
        pv.view = Viewport::default();
        let path = pv.path.clone();
        let whole = photo.source == (w, h);
        if image::can_save(&path) && whole {
            let r = image::save(&path, &photo.px, w, h);
            if let Err(e) = r {
                self.snack(tr_fmt("Couldn't save the turn: {error}", &[("error", &e)]));
            }
        }
        self.invalidate();
    }

    fn delete_photo(&mut self) {
        let Some(pv) = self.photo.as_ref() else { return };
        let path = pv.path.clone();
        if recycle(&path) {
            let pv = self.photo.as_mut().unwrap();
            pv.siblings.remove(pv.at);
            if pv.siblings.is_empty() {
                self.photo = None;
                self.snack(tr("Moved to the Recycle Bin"));
                self.show_library();
                return;
            }
            pv.at = pv.at.min(pv.siblings.len() - 1);
            pv.path = pv.siblings[pv.at].clone();
            self.load_photo();
            self.snack(tr("Moved to the Recycle Bin"));
        } else {
            self.snack(tr("Couldn't delete this photo"));
        }
    }

    // ---- Editing ----

    pub fn start_edit(&mut self) {
        let Some(pv) = self.photo.as_mut() else { return };
        let Some(photo) = pv.photo.as_ref() else { return };
        if pv.anim.is_some() {
            return;
        }
        let s = (EDIT_PREVIEW as f64 / photo.w.max(photo.h) as f64).min(1.0);
        let base = if s < 1.0 { shrink(&photo.px, photo.w, photo.h, s) } else { (photo.px.clone(), photo.w, photo.h) };
        pv.edit = Some(EditState { edits: Edits::default(), tab: 0, aspect: Aspect::Free, base, preview: None, stale: true, drag: None });
        pv.slideshow = None;
        pv.info = false;
        self.invalidate();
    }

    /// Rebuilds the editor's preview after a change.
    pub fn edit_preview(&mut self) {
        let gfx = self.gfx.clone();
        let Some(e) = self.photo.as_mut().and_then(|p| p.edit.as_mut()) else { return };
        if !e.stale {
            return;
        }
        e.stale = false;
        // Cropping shows the whole photo with the frame over it.
        let shown = if e.tab == 0 { Edits { crop: Crop::FULL, ..e.edits } } else { e.edits };
        let (px, w, h) = shown.apply(&e.base.0, e.base.1, e.base.2);
        e.preview = bitmap(&gfx, &px, w, h).map(|b| (b, w, h));
    }

    pub fn edit_change(&mut self, f: impl FnOnce(&mut EditState)) {
        if let Some(e) = self.photo.as_mut().and_then(|p| p.edit.as_mut()) {
            f(e);
            e.stale = true;
        }
        self.invalidate();
    }

    /// The oriented photo's pixel size (what crop ratios refer to).
    fn edit_dims(&self) -> (u32, u32) {
        self.photo
            .as_ref()
            .and_then(|p| Some((p.edit.as_ref()?, p.photo.as_ref()?)))
            .map(|(e, ph)| e.edits.orient.size(ph.w, ph.h))
            .unwrap_or((1, 1))
    }

    fn set_aspect(&mut self, a: Aspect) {
        let (w, h) = self.edit_dims();
        self.edit_change(|e| {
            e.aspect = a;
            if let Some(r) = a.ratio(w, h) {
                e.edits.crop = Crop::FULL.to_ratio(r, w, h);
            }
        });
    }

    /// Saves the edits over the photo (`copy`: next to it).
    pub fn save_edit(&mut self, copy: bool) -> Result<PathBuf, String> {
        let pv = self.photo.as_ref().ok_or("no photo")?;
        let e = pv.edit.as_ref().ok_or("not editing")?;
        let photo = pv.photo.as_ref().ok_or("no photo")?;
        // Edit the file's own pixels when the copy in memory was shrunk.
        let full = if photo.source != (photo.w, photo.h) { image::load(&pv.path, u32::MAX).ok() } else { None };
        let (src, sw, sh) = match &full {
            Some(f) => (&f.px, f.w, f.h),
            None => (&photo.px, photo.w, photo.h),
        };
        let (px, w, h) = e.edits.apply(src, sw, sh);
        let mut target = pv.path.clone();
        if copy || !image::can_save(&target) {
            let dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
            let mut name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !image::can_save(&target) {
                name = format!("{}.png", name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name));
            }
            target = dir.join(wex_core::media::edit::copy_name(&name, |n| dir.join(n).exists()));
        }
        image::save(&target, &px, w, h)?;
        crate::log(&format!("saved {} ({w}x{h})", target.display()));
        let pv = self.photo.as_mut().unwrap();
        pv.edit = None;
        if target != pv.path {
            pv.siblings.insert(pv.at + 1, target.clone());
            pv.at += 1;
            pv.path = target.clone();
        }
        self.load_photo();
        Ok(target)
    }

    // ---- Playing ----

    /// Opens the queue's current item in the player.
    pub fn play_current(&mut self, playing: bool) {
        let Some(path) = self.queue.current().cloned() else {
            self.stop();
            return;
        };
        let path = PathBuf::from(path);
        self.online.current = None;
        self.online.playing = None;
        self.pv.player = None;
        self.pv.bmp = None;
        self.pv.sub_bmps.clear();
        self.pv.frames = 0;
        self.pv.error = None;
        self.pv.scrub = None;
        let max = self.max_video_size();
        match Player::open(&path, 0.0, !playing, self.volume, self.muted, max) {
            Ok(p) => {
                let info = &p.info;
                let file_title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let track = self.lib.index_of(&path.to_string_lossy()).map(|i| self.lib.tracks[i].clone());
                self.pv.title = info.tag("title").map(str::to_string).or(track.as_ref().map(|t| t.title.clone())).unwrap_or(file_title);
                self.pv.artist = info.tag("artist").or(info.tag("album_artist")).unwrap_or("").to_string();
                self.pv.album = info.tag("album").unwrap_or("").to_string();
                self.pv.cover = info.cover.clone();
                self.pv.art = None;
                if !p.has_video() {
                    let cover = info.cover.as_ref().and_then(|b| image::load_bytes(b, 640)).or_else(|| library::cover(&path, 640));
                    self.pv.art = cover.and_then(|c| bitmap(&self.gfx, &c.px, c.w, c.h));
                }
                self.pv.ext_subs = sidecar_subs(&path);
                self.pv.ext_sub =
                    if self.raw.media.subtitles && p.sub_stream().is_none() && !self.pv.ext_subs.is_empty() { Some(0) } else { None };
                if !self.raw.media.subtitles {
                    p.select_sub(None);
                }
                if let Some(s) = &self.smtc {
                    s.set(!p.has_video(), &self.pv.title, &self.pv.artist, &self.pv.album, self.pv.cover.as_deref());
                    s.status(Some(playing));
                }
                let music = !p.has_video();
                self.pv.player = Some(p);
                self.pv.controls_until = now() + 3.0;
                if music {
                    self.lib.played(&path.to_string_lossy());
                    library::save_library(&self.lib_file, &self.lib);
                }
                let t = if self.pv.artist.is_empty() { self.pv.title.clone() } else { format!("{} - {}", self.pv.title, self.pv.artist) };
                self.set_title(&t);
                crate::log(&format!("playing {}", path.display()));
            }
            Err(e) => {
                crate::log(&format!("can't play {}: {e}", path.display()));
                self.pv.error = Some(match crate::ff::load_error() {
                    Some(why) => why,
                    None => tr_fmt("This file can't be played. {error}", &[("error", &e)]),
                });
                self.pv.title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            }
        }
        self.invalidate();
    }

    pub fn max_video_size(&self) -> (u32, u32) {
        window::monitor_of_window(self.hwnd)
            .map(|m| (m.bounds.width().max(640) as u32, m.bounds.height().max(360) as u32))
            .unwrap_or((1920, 1080))
    }

    pub fn stop(&mut self) {
        self.pv.player = None;
        self.pv.bmp = None;
        if let Some(s) = &self.smtc {
            s.status(None);
        }
        self.invalidate();
    }

    pub fn playing(&self) -> bool {
        self.pv.player.as_ref().is_some_and(|p| !p.paused())
    }

    pub fn toggle_play(&mut self) {
        match &self.pv.player {
            Some(p) => {
                let paused = !p.paused();
                if !paused && p.ended() {
                    p.seek(0.0, true);
                }
                p.set_paused(paused);
                if let Some(s) = &self.smtc {
                    s.status(Some(!paused));
                }
            }
            None if !self.queue.is_empty() => self.play_current(true),
            None => {}
        }
        self.pv.controls_until = now() + 3.0;
        self.invalidate();
    }

    pub fn next_track(&mut self, ended: bool) {
        if self.online.playing.is_some() && self.online.current.is_some() {
            if !self.online_step(1) && ended {
                if let Some(p) = &self.pv.player {
                    p.set_paused(true);
                }
            }
            self.invalidate();
            return;
        }
        let playing = !ended || self.queue.repeat != Repeat::Off || self.queue.position() + 1 < self.queue.len();
        if self.queue.next(ended).is_some() {
            self.play_current(true);
        } else if ended {
            // The end of the queue: stop at the start of the last item.
            if let Some(p) = &self.pv.player {
                p.set_paused(true);
                p.seek(0.0, true);
            }
            if let Some(s) = &self.smtc {
                s.status(Some(false));
            }
        }
        let _ = playing;
        self.invalidate();
    }

    pub fn prev_track(&mut self) {
        // Past the first seconds, Previous starts the song again.
        if let Some(p) = &self.pv.player {
            if p.clock() > 3.0 {
                p.seek(0.0, true);
                return;
            }
        }
        if self.online.current.is_some() {
            if !self.online_step(-1) {
                if let Some(p) = &self.pv.player {
                    p.seek(0.0, true);
                }
            }
            return;
        }
        if self.queue.position() > 0 || self.queue.repeat == Repeat::All {
            self.queue.prev();
            self.play_current(true);
        } else if let Some(p) = &self.pv.player {
            p.seek(0.0, true);
        }
    }

    pub fn seek_by(&mut self, secs: f64) {
        if let Some(p) = &self.pv.player {
            p.seek(p.clock() + secs, true);
        }
        self.pv.controls_until = now() + 3.0;
        self.invalidate();
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        if self.volume > 0.0 {
            self.muted = false;
        }
        if let Some(p) = &self.pv.player {
            p.set_volume(self.volume, self.muted);
        }
        self.save_setting("volume", &format!("{:.2}", self.volume));
        self.save_setting("muted", if self.muted { "true" } else { "false" });
        self.invalidate();
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(p) = &self.pv.player {
            p.set_volume(self.volume, self.muted);
        }
        self.save_setting("muted", if self.muted { "true" } else { "false" });
        self.invalidate();
    }

    pub fn set_speed(&mut self, s: f64) {
        if let Some(p) = &self.pv.player {
            p.set_speed(s);
            self.snack(tr_fmt("Speed: {speed}", &[("speed", &media::speed_label(s))]));
        }
    }

    pub fn toggle_shuffle(&mut self) {
        let on = !self.queue.shuffled();
        self.queue.set_shuffle(on);
        self.save_setting("shuffle", if on { "true" } else { "false" });
        self.invalidate();
    }

    pub fn cycle_repeat(&mut self) {
        self.queue.repeat = self.queue.repeat.cycle();
        let v = match self.queue.repeat {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        };
        self.save_setting("repeat", &format!("\"{v}\""));
        self.invalidate();
    }

    /// Steps a frame (forward or back) while paused.
    pub fn frame_step(&mut self, forward: bool) {
        let Some(p) = &self.pv.player else { return };
        if !p.has_video() {
            return;
        }
        p.set_paused(true);
        if forward {
            if let Some(f) = p.step() {
                self.upload_frame(f);
            }
        } else {
            p.step_back();
        }
        if let Some(s) = &self.smtc {
            s.status(Some(false));
        }
        self.invalidate();
    }

    fn upload_frame(&mut self, f: crate::player::VideoFrame) {
        let reuse = matches!(&self.pv.bmp, Some((_, w, h)) if *w == f.w && *h == f.h);
        if reuse {
            if let Some((b, _, _)) = &self.pv.bmp {
                unsafe {
                    let _ = b.CopyFromMemory(None, f.data.as_ptr() as *const _, f.w * 4);
                }
            }
        } else {
            self.pv.bmp = bitmap_premul(&self.gfx, &f.data, f.w, f.h).map(|b| (b, f.w, f.h));
        }
        self.pv.frames += 1;
    }

    /// Plays songs of the library: `list` (indices into its tracks), from `start`.
    pub fn play_tracks(&mut self, list: &[usize], start: usize, shuffle: bool) {
        let items: Vec<String> = list.iter().filter_map(|&i| self.lib.tracks.get(i)).map(|t| t.path.clone()).collect();
        if items.is_empty() {
            return;
        }
        if shuffle && !self.queue.shuffled() {
            self.toggle_shuffle();
        }
        let start = if shuffle { (now() * 1000.0) as usize % items.len() } else { start };
        self.queue.set(items, start);
        self.play_current(true);
        self.invalidate();
    }

    // ---- Mini player and full screen ----

    pub fn toggle_mini(&mut self) {
        let hwnd = self.hwnd;
        if let Some((rect, style, ex)) = self.mini.take() {
            unsafe {
                SetWindowLongW(hwnd, GWL_STYLE, style as i32);
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_NOTOPMOST),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
            self.invalidate();
            return;
        }
        if self.fullscreen.is_some() {
            self.toggle_fullscreen();
        }
        let Some(mon) = window::monitor_of_window(hwnd) else { return };
        let s = self.scale();
        let video = self.pv.player.as_ref().is_some_and(|p| p.has_video());
        let (w, h) = if video { (400.0 * s, 225.0 * s) } else { (360.0 * s, 112.0 * s) };
        let margin = 16.0 * s;
        let x = mon.work.right as f32 - margin - w;
        let y = mon.work.bottom as f32 - margin - h;
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = GetWindowRect(hwnd, &mut r);
            }
            self.mini = Some((r, style, ex));
            SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_THICKFRAME | WS_VISIBLE).0 as i32);
            SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOPMOST.0) as i32);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x as i32, y as i32, w as i32, h as i32, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        round_corners(hwnd);
        self.pv.controls_until = now() + 2.0;
        self.invalidate();
    }

    /// After the mini player is moved: it settles into the nearest corner.
    fn dock_mini(&mut self) {
        if self.mini.is_none() {
            return;
        }
        let Some(mon) = window::monitor_of_window(self.hwnd) else { return };
        let r = window::window_rect(self.hwnd);
        let win = Rect::new(r.left as f32, r.top as f32, r.width() as f32, r.height() as f32);
        let work = Rect::new(mon.work.left as f32, mon.work.top as f32, mon.work.width() as f32, mon.work.height() as f32);
        let d = media::dock_corner(win, work, 16.0 * self.scale());
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), d.x as i32, d.y as i32, d.w as i32, d.h as i32, SWP_NOACTIVATE);
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        let hwnd = self.hwnd;
        if let Some((rect, style)) = self.fullscreen.take() {
            unsafe {
                SetWindowLongW(hwnd, GWL_STYLE, style as i32);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_FRAMECHANGED | SWP_NOZORDER,
                );
            }
            return;
        }
        if self.mini.is_some() {
            self.toggle_mini();
        }
        let Some(mon) = window::monitor_of_window(hwnd) else { return };
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            self.fullscreen = Some((r, style));
            SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as i32);
            let m = mon.bounds;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), m.left, m.top, m.width(), m.height(), SWP_FRAMECHANGED);
        }
    }

    // ---- Quick Look ----

    pub fn peek_show(&mut self, path: &Path) {
        let Some(pk) = self.peek.as_mut() else { return };
        pk.path = path.to_path_buf();
        pk.scroll = 0.0;
        pk.content = PeekContent::Loading;
        self.pv.player = None;
        self.pv.bmp = None;
        self.pv.art = None;
        self.photo = None;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.set_title(&name);
        let hwnd = self.hwnd.0 as isize;
        let content = match kind(path) {
            Kind::Image => {
                self.photo = Some(PhotoView {
                    path: path.to_path_buf(),
                    siblings: vec![path.to_path_buf()],
                    at: 0,
                    photo: None,
                    bmp: None,
                    view: Viewport::default(),
                    error: None,
                    edit: None,
                    info: false,
                    slideshow: None,
                    anim: None,
                    pan: None,
                });
                self.load_photo();
                PeekContent::Photo
            }
            Kind::Video | Kind::Audio => {
                self.queue.set(vec![path.to_string_lossy().into_owned()], 0);
                self.play_current(true);
                PeekContent::Player
            }
            Kind::Pdf => {
                let w = (self.size().0 * self.scale()) as u32;
                crate::peek::load_pdf(hwnd, path, w.clamp(400, 2400));
                PeekContent::Loading
            }
            Kind::Text => {
                crate::peek::load_text(hwnd, path);
                PeekContent::Loading
            }
            Kind::Other => PeekContent::Unsupported,
        };
        if let Some(pk) = self.peek.as_mut() {
            pk.content = content;
        }
        self.set_title(&name);
        self.invalidate();
    }

    /// Asks the file manager for the next file (arrow keys in Quick Look).
    fn peek_nav(&self, vk: u16) {
        if let Some(pk) = &self.peek {
            unsafe {
                let _ = PostMessageW(Some(pk.owner), peek_nav_message(), WPARAM(vk as usize), LPARAM(0));
            }
        }
    }

    fn peek_open_full(&mut self) {
        if let Some(pk) = &self.peek {
            let path = pk.path.clone();
            let exe = std::env::current_exe().unwrap_or_default();
            let target = if media::is_media(&path) { exe.to_string_lossy().into_owned() } else { path.to_string_lossy().into_owned() };
            let (op, t) = (wide("open"), wide(&target));
            let args = wide(&format!("\"{}\"", path.display()));
            unsafe {
                ShellExecuteW(
                    None,
                    PCWSTR(op.as_ptr()),
                    PCWSTR(t.as_ptr()),
                    if media::is_media(&path) { PCWSTR(args.as_ptr()) } else { PCWSTR::null() },
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
        }
        self.close();
    }

    pub fn close(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    // ---- The library's lists ----

    /// The songs the current page lists (or the search found).
    pub fn list(&self) -> Vec<usize> {
        if let Some(f) = &self.found {
            return f.clone();
        }
        match (self.detail, self.lib_view) {
            (Some(Detail::Album(i)), _) => self.albums.get(i).map(|a| a.tracks.clone()).unwrap_or_default(),
            (Some(Detail::Artist(i)), _) => self.artists.get(i).map(|a| a.tracks.clone()).unwrap_or_default(),
            (Some(Detail::Genre(i)), _) => self.genres.get(i).map(|a| a.tracks.clone()).unwrap_or_default(),
            (Some(Detail::Playlist(i)), _) => self.lib.playlist_tracks(i),
            (None, LibView::Songs) => self.songs.clone(),
            (None, LibView::Recent) => self.lib.recent.iter().filter_map(|p| self.lib.index_of(p)).collect(),
            _ => Vec::new(),
        }
    }

    /// Whether the page shows song rows (not cards or groups).
    pub fn shows_songs(&self) -> bool {
        self.found.is_some() || self.detail.is_some() || matches!(self.lib_view, LibView::Songs | LibView::Recent)
    }

    pub fn album_key(a: &Album) -> String {
        format!("{}\u{1}{}", sort_key(&a.title), sort_key(&a.artist))
    }

    /// An album's cover, asked for if not yet loaded.
    pub fn album_art(&mut self, a: usize) -> Option<ID2D1Bitmap1> {
        let al = self.albums.get(a)?;
        let key = App::album_key(al);
        if let Some(b) = self.art.get(&key) {
            return b.clone();
        }
        if self.art_pending.insert(key.clone()) {
            let first = al.tracks.first().and_then(|&i| self.lib.tracks.get(i)).map(|t| t.path.clone())?;
            if let Some(l) = &self.art_loader {
                l.request(&key, &first);
            }
        }
        None
    }

    /// The cover of the album a song is on.
    pub fn track_art(&mut self, track: usize) -> Option<ID2D1Bitmap1> {
        let t = self.lib.tracks.get(track)?;
        let (title, artist) = (sort_key(t.album_or_unknown()), sort_key(t.album_artist_or_artist()));
        let a = self.albums.iter().position(|a| sort_key(&a.title) == title && sort_key(&a.artist) == artist)?;
        self.album_art(a)
    }

    fn open_detail(&mut self, d: Detail) {
        self.detail = Some(d);
        self.scroll = 0.0;
        self.search.edit.set_text("");
        self.found = None;
        self.invalidate();
    }

    pub fn nav(&mut self, v: LibView) {
        self.lib_view = v;
        self.detail = None;
        self.scroll = 0.0;
        self.search.edit.set_text("");
        self.found = None;
        self.mode = Mode::Library;
        self.online.field_focus = None;
        self.online_opened();
        self.invalidate();
    }

    /// The library body's rect (right of the rail, under the title, over the bar).
    pub fn body(&self) -> Rect {
        let (w, h) = self.size();
        let bar = if self.queue.is_empty() { 0.0 } else { BAR_H };
        Rect::new(RAIL_W, TOP_H + 56.0, (w - RAIL_W - 16.0).max(1.0), (h - TOP_H - 56.0 - bar).max(1.0))
    }

    /// How tall the current page's content is.
    pub fn content_h(&self) -> f32 {
        let b = self.body();
        let header = if self.detail.is_some() { 200.0 } else { 0.0 };
        if self.is_online_view() {
            return self.online_content_h();
        }
        if self.shows_songs() {
            return header + self.list().len() as f32 * ROW_H + 24.0;
        }
        match self.lib_view {
            LibView::Albums => {
                let (cols, _, card_h) = grid(b.w);
                header + (self.albums.len().div_ceil(cols)) as f32 * (card_h + 16.0) + 24.0
            }
            LibView::Artists => self.artists.len() as f32 * ROW_H + 24.0,
            LibView::Genres => self.genres.len() as f32 * ROW_H + 24.0,
            LibView::Playlists => (self.lib.playlists.len() + 1) as f32 * ROW_H + 24.0,
            LibView::Queue => self.queue.len() as f32 * ROW_H + 24.0,
            _ => 0.0,
        }
    }

    pub fn clamp_scroll(&mut self) {
        let max = (self.content_h() - self.body().h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max);
    }

    fn activate_row(&mut self, i: usize) {
        if self.shows_songs() {
            let list = self.list();
            self.play_tracks(&list, i, false);
            return;
        }
        match self.lib_view {
            LibView::Artists => self.open_detail(Detail::Artist(i)),
            LibView::Genres => self.open_detail(Detail::Genre(i)),
            LibView::Playlists => {
                if i == self.lib.playlists.len() {
                    self.new_playlist(Vec::new());
                } else {
                    self.open_detail(Detail::Playlist(i));
                }
            }
            LibView::Queue => {
                self.queue.jump(i);
                self.play_current(true);
            }
            _ => {}
        }
    }

    fn new_playlist(&mut self, paths: Vec<String>) {
        let n = self.lib.playlists.len() + 1;
        let at = self.lib.new_playlist(&tr_fmt("Playlist {n}", &[("n", &n)]), paths);
        library::save_library(&self.lib_file, &self.lib);
        let mut field = TextBox::new(text(&self.theme, self.theme.font_size + 1.0));
        field.edit.set_text(&self.lib.playlists[at].name);
        field.edit.select_all();
        self.dialog = Some(Dialog { title: tr("Name the playlist").into(), field, ok: tr("Save").into(), playlist: Some(at) });
        self.invalidate();
    }

    fn row_menu(&mut self, i: usize, at: Point) {
        if !self.shows_songs() && self.lib_view != LibView::Queue {
            return;
        }
        let mut items = Vec::new();
        if self.lib_view == LibView::Queue && self.detail.is_none() && self.found.is_none() {
            items.push(MenuEntry { label: tr("Play").into(), cmd: Some(Cmd::PlayNow(i)), checked: false });
            items.push(MenuEntry { label: tr("Remove from Now playing").into(), cmd: Some(Cmd::RemoveFromQueue(i)), checked: false });
        } else {
            let Some(&track) = self.list().get(i) else { return };
            items.push(MenuEntry { label: tr("Play").into(), cmd: Some(Cmd::PlayNow(i)), checked: false });
            items.push(MenuEntry { label: tr("Play next").into(), cmd: Some(Cmd::PlayNext(track)), checked: false });
            items.push(MenuEntry { label: tr("Add to Now playing").into(), cmd: Some(Cmd::AddToQueue(track)), checked: false });
            for (k, p) in self.lib.playlists.iter().enumerate() {
                items.push(MenuEntry {
                    label: tr_fmt("Add to {name}", &[("name", &p.name)]),
                    cmd: Some(Cmd::AddToPlaylist(track, k)),
                    checked: false,
                });
            }
            items.push(MenuEntry { label: tr("Add to a new playlist").into(), cmd: Some(Cmd::NewPlaylistWith(track)), checked: false });
            if let Some(Detail::Playlist(p)) = self.detail {
                items.push(MenuEntry {
                    label: tr("Remove from this playlist").into(),
                    cmd: Some(Cmd::RemoveFromPlaylist(p, i)),
                    checked: false,
                });
            }
            items.push(MenuEntry { label: tr("Open file location").into(), cmd: Some(Cmd::OpenLocation(track)), checked: false });
        }
        self.open_menu(items, at);
    }

    pub fn open_menu(&mut self, items: Vec<MenuEntry>, at: Point) {
        let (w, h) = self.size();
        let mw = 260.0;
        let mh = items.len() as f32 * MENU_ROW + 12.0;
        let x = at.x.min(w - mw - 8.0).max(8.0);
        let y = if at.y + mh > h - 8.0 { (at.y - mh).max(8.0) } else { at.y };
        self.menu = Some(Menu { items, rect: Rect::new(x, y, mw, mh), hover: None });
        self.invalidate();
    }

    fn speed_menu(&mut self, at: Point) {
        let cur = self.pv.player.as_ref().map(|p| p.speed()).unwrap_or(1.0);
        let items = media::SPEEDS
            .iter()
            .map(|&s| MenuEntry { label: media::speed_label(s), cmd: Some(Cmd::Speed(s)), checked: (s - cur).abs() < 1e-6 })
            .collect();
        self.open_menu(items, at);
    }

    fn subtitle_menu(&mut self, at: Point) {
        let Some(p) = &self.pv.player else { return };
        let cur = p.sub_stream();
        let mut items =
            vec![MenuEntry { label: tr("Off").into(), cmd: Some(Cmd::SubOff), checked: cur.is_none() && self.pv.ext_sub.is_none() }];
        for (n, s) in p.info.of(crate::ff::StreamKind::Subtitle).iter().enumerate() {
            items.push(MenuEntry { label: s.label(n), cmd: Some(Cmd::Sub(Some(s.index))), checked: cur == Some(s.index) });
        }
        for (n, (label, _)) in self.pv.ext_subs.iter().enumerate() {
            items.push(MenuEntry {
                label: tr_fmt("{label} (file)", &[("label", &label)]),
                cmd: Some(Cmd::ExtSub(n)),
                checked: self.pv.ext_sub == Some(n),
            });
        }
        self.open_menu(items, at);
    }

    fn audio_menu(&mut self, at: Point) {
        let Some(p) = &self.pv.player else { return };
        let cur = p.audio_stream();
        let items = p
            .info
            .of(crate::ff::StreamKind::Audio)
            .iter()
            .enumerate()
            .map(|(n, s)| MenuEntry { label: s.label(n), cmd: Some(Cmd::Audio(s.index)), checked: cur == Some(s.index) })
            .collect();
        self.open_menu(items, at);
    }

    pub fn run_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Quality(h) => self.set_quality(h),
            Cmd::SpDevice(i) => {
                if let Some(d) = self.online.sp_devices.get(i) {
                    let id = d.id.clone();
                    self.sp_send(wex_core::media::spotify::Command::Transfer(id));
                }
            }
            Cmd::Speed(s) => self.set_speed(s),
            Cmd::Sub(s) => {
                if let Some(p) = &self.pv.player {
                    p.select_sub(s);
                }
                self.pv.ext_sub = None;
            }
            Cmd::ExtSub(n) => {
                if let Some(p) = &self.pv.player {
                    p.select_sub(None);
                }
                self.pv.ext_sub = Some(n);
            }
            Cmd::SubOff => {
                if let Some(p) = &self.pv.player {
                    p.select_sub(None);
                }
                self.pv.ext_sub = None;
            }
            Cmd::Audio(i) => {
                if let Some(p) = &self.pv.player {
                    p.select_audio(i);
                }
            }
            Cmd::PlayNow(i) => self.activate_row(i),
            Cmd::PlayNext(t) => {
                if let Some(track) = self.lib.tracks.get(t) {
                    let was_empty = self.queue.is_empty();
                    self.queue.play_next(track.path.clone());
                    if was_empty {
                        self.play_current(true);
                    }
                    self.snack(tr("Plays next"));
                }
            }
            Cmd::AddToQueue(t) => {
                if let Some(track) = self.lib.tracks.get(t) {
                    let was_empty = self.queue.is_empty();
                    self.queue.add(track.path.clone());
                    if was_empty {
                        self.play_current(true);
                    }
                    self.snack(tr("Added to Now playing"));
                }
            }
            Cmd::AddToPlaylist(t, p) => {
                if let Some(tr) = self.lib.tracks.get(t) {
                    let path = tr.path.clone();
                    self.lib.add_to_playlist(p, &[path]);
                    library::save_library(&self.lib_file, &self.lib);
                    let name = self.lib.playlists[p].name.clone();
                    self.snack(tr_fmt("Added to {name}", &[("name", &name)]));
                }
            }
            Cmd::NewPlaylistWith(t) => {
                let paths = self.lib.tracks.get(t).map(|tr| vec![tr.path.clone()]).unwrap_or_default();
                self.new_playlist(paths);
            }
            Cmd::RemoveFromPlaylist(p, i) => {
                if let Some(pl) = self.lib.playlists.get_mut(p) {
                    if i < pl.paths.len() {
                        pl.paths.remove(i);
                    }
                }
                library::save_library(&self.lib_file, &self.lib);
            }
            Cmd::RemoveFromQueue(i) => {
                let current = i == self.queue.position();
                self.queue.remove(i);
                if current {
                    self.play_current(self.playing());
                }
            }
            Cmd::OpenLocation(t) => {
                if let Some(tr) = self.lib.tracks.get(t) {
                    open_folder_of(&tr.path);
                }
            }
        }
        self.invalidate();
    }

    // ---- Clicks ----

    pub fn hit(&self, p: Point) -> Hit {
        if let Some(m) = &self.menu {
            for i in 0..m.items.len() {
                if m.row_rect(i).contains(p) {
                    return Hit::Menu(i);
                }
            }
            return Hit::None;
        }
        for t in self.targets.iter().rev() {
            if t.r.contains(p) {
                return t.hit;
            }
        }
        Hit::None
    }

    pub fn target_rect(&self, h: Hit) -> Option<Rect> {
        self.targets.iter().find(|t| t.hit == h).map(|t| t.r)
    }

    /// A click (or UI Automation's Invoke) on `h`.
    pub fn activate(&mut self, h: Hit) {
        let below = |a: &App, h: Hit| a.target_rect(h).map(|r| Point::new(r.x, r.bottom() + 4.0)).unwrap_or_default();
        let above = |a: &App, h: Hit| a.target_rect(h).map(|r| Point::new(r.x, r.y - 4.0)).unwrap_or_default();
        match h {
            Hit::Caption(0) => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Caption(1) => unsafe {
                let zoomed = IsZoomed(self.hwnd).as_bool();
                let _ = ShowWindow(self.hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Caption(_) => self.close(),
            Hit::Prev => self.photo_step(-1),
            Hit::Next => self.photo_step(1),
            Hit::Nav(i) => self.nav(LibView::ALL[i as usize]),
            Hit::SearchClear => {
                self.search.edit.set_text("");
                self.refilter();
                self.invalidate();
            }
            Hit::Search => {
                self.search_focus = true;
                self.invalidate();
            }
            Hit::Row(i) => self.activate_row(i),
            Hit::On(o) => self.online_activate(o),
            Hit::Card(i) => self.open_detail(Detail::Album(i)),
            Hit::Back if self.is_online_view() => self.online_back(),
            Hit::Back => {
                self.detail = None;
                self.scroll = 0.0;
                self.invalidate();
            }
            Hit::Menu(i) => {
                let cmd = self.menu.take().and_then(|m| m.items.into_iter().nth(i)).and_then(|e| e.cmd);
                if let Some(c) = cmd {
                    self.run_cmd(c);
                }
                self.invalidate();
            }
            Hit::EditTab(t) => self.edit_change(|e| e.tab = t),
            Hit::Aspect(a) => self.set_aspect(Aspect::ALL[a as usize]),
            Hit::Dialog(b) => self.dialog_button(b == 0),
            Hit::Tool(t) => match t {
                Tool::ZoomIn => self.zoom(true),
                Tool::ZoomOut => self.zoom(false),
                Tool::Fit => {
                    if let Some(pv) = self.photo.as_mut() {
                        pv.view = Viewport::default();
                    }
                    self.invalidate();
                }
                Tool::RotateLeft | Tool::RotateRight => {
                    let cw = t == Tool::RotateRight;
                    if self.photo.as_ref().is_some_and(|p| p.edit.is_some()) {
                        let (w, h) = self.edit_dims();
                        self.edit_change(|e| {
                            e.edits.orient = e.edits.orient.rotate(cw);
                            e.edits.crop = Crop::FULL;
                            if let Some(r) = e.aspect.ratio(h, w) {
                                e.edits.crop = Crop::FULL.to_ratio(r, h, w);
                            }
                        });
                    } else {
                        self.quick_rotate(cw);
                    }
                }
                Tool::FlipH => self.edit_change(|e| e.edits.orient = e.edits.orient.flip_h()),
                Tool::FlipV => self.edit_change(|e| e.edits.orient = e.edits.orient.flip_v()),
                Tool::Edit => self.start_edit(),
                Tool::Delete => self.delete_photo(),
                Tool::Info => {
                    if let Some(pv) = self.photo.as_mut() {
                        pv.info = !pv.info;
                    }
                    self.invalidate();
                }
                Tool::Slideshow => {
                    let secs = self.raw.media.slideshow_secs.max(1) as f64;
                    if let Some(pv) = self.photo.as_mut() {
                        pv.slideshow = if pv.slideshow.is_some() { None } else { Some(now() + secs) };
                    }
                    if self.photo.as_ref().is_some_and(|p| p.slideshow.is_some()) && self.fullscreen.is_none() {
                        self.toggle_fullscreen();
                    }
                    self.invalidate();
                }
                Tool::OpenFolder => {
                    let p = match self.mode {
                        Mode::Photo => self.photo.as_ref().map(|p| p.path.to_string_lossy().into_owned()),
                        _ => self.queue.current().cloned(),
                    };
                    if let Some(p) = p {
                        open_folder_of(&p);
                    }
                }
                Tool::Save | Tool::SaveCopy => match self.save_edit(t == Tool::SaveCopy) {
                    Ok(p) => {
                        let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.snack(tr_fmt("Saved {name}", &[("name", &n)]));
                    }
                    Err(e) => self.snack(tr_fmt("Couldn't save: {error}", &[("error", &e)])),
                },
                Tool::Cancel => {
                    if let Some(pv) = self.photo.as_mut() {
                        pv.edit = None;
                    }
                    self.invalidate();
                }
                Tool::Reset => self.edit_change(|e| {
                    if e.tab == 0 {
                        e.edits.orient = Default::default();
                        e.edits.crop = Crop::FULL;
                        e.aspect = Aspect::Free;
                    } else {
                        e.edits.adjust = Default::default();
                    }
                }),
                Tool::Play => self.toggle_play(),
                Tool::PrevTrack => self.prev_track(),
                Tool::NextTrack => self.next_track(false),
                Tool::Back10 => self.seek_by(-10.0),
                Tool::Fwd10 => self.seek_by(10.0),
                Tool::Shuffle => self.toggle_shuffle(),
                Tool::Repeat => self.cycle_repeat(),
                Tool::Mute => self.toggle_mute(),
                Tool::Speed => self.speed_menu(above(self, h)),
                Tool::Subtitles => self.subtitle_menu(above(self, h)),
                Tool::AudioTracks => self.audio_menu(above(self, h)),
                Tool::Mini => self.toggle_mini(),
                Tool::Fullscreen => self.toggle_fullscreen(),
                Tool::Library => {
                    if self.mini.is_some() {
                        self.toggle_mini();
                    }
                    if self.fullscreen.is_some() {
                        self.toggle_fullscreen();
                    }
                    self.show_library();
                }
                Tool::NowPlaying => {
                    self.came_from = Some(self.mode);
                    self.mode = Mode::Player;
                    self.pv.controls_until = now() + 3.0;
                    self.invalidate();
                }
                Tool::PlayAll | Tool::ShuffleAll => {
                    let list = self.list();
                    self.play_tracks(&list, 0, t == Tool::ShuffleAll);
                }
                Tool::NewPlaylist => self.new_playlist(Vec::new()),
                Tool::DeletePlaylist => {
                    if let Some(Detail::Playlist(p)) = self.detail {
                        if p < self.lib.playlists.len() {
                            self.lib.playlists.remove(p);
                            library::save_library(&self.lib_file, &self.lib);
                        }
                        self.detail = None;
                        self.invalidate();
                    }
                }
                Tool::ClearQueue => {
                    self.queue.clear_others();
                    self.invalidate();
                }
                Tool::PeekOpen => self.peek_open_full(),
                Tool::Rescan => self.rescan(),
            },
            _ => {}
        }
        let _ = below;
    }

    fn dialog_button(&mut self, ok: bool) {
        let Some(d) = self.dialog.take() else { return };
        if ok {
            if let Some(p) = d.playlist {
                let name = d.field.edit.text().trim().to_string();
                if !name.is_empty() {
                    if let Some(pl) = self.lib.playlists.get_mut(p) {
                        pl.name = name;
                    }
                    library::save_library(&self.lib_file, &self.lib);
                }
            }
        }
        self.invalidate();
    }

    /// A drag on a slider or the seek bar, at `p`.
    pub fn drag(&mut self, h: Hit, p: Point, done: bool) {
        let Some(r) = self.target_rect(h) else { return };
        let f = ((p.x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
        match h {
            Hit::Seek => {
                if let Some(pl) = &self.pv.player {
                    let t = f as f64 * pl.duration();
                    self.pv.scrub = if done { None } else { Some(t) };
                    pl.seek(t, done);
                }
                self.pv.controls_until = now() + 3.0;
            }
            Hit::Volume => self.set_volume(f),
            Hit::On(o) => self.online_drag(o, f, done),
            Hit::Slider(i) => {
                let v = f * 2.0 - 1.0;
                let v = if v.abs() < 0.03 { 0.0 } else { v };
                self.edit_change(|e| match i {
                    0 => e.edits.adjust.brightness = v,
                    1 => e.edits.adjust.contrast = v,
                    _ => e.edits.adjust.saturation = v,
                });
            }
            _ => {}
        }
        self.invalidate();
    }

    /// The rect the photo (or its preview) is drawn in, while editing.
    pub fn edit_dest(&self) -> Option<Rect> {
        let e = self.photo.as_ref()?.edit.as_ref()?;
        let (_, w, h) = e.preview.as_ref()?;
        let c = self.canvas().inset(24.0, 24.0);
        Some(wex_core::media::view::letterbox(*w as f32, *h as f32, c))
    }

    /// `p` as the photo being edited sees it: the photo is drawn the right
    /// way round in a mirrored window, so its own left and right are not
    /// mirrored.
    fn in_photo(&self, p: Point) -> Point {
        match self.edit_dest() {
            Some(d) if self.surface.mirrored() => Point::new(2.0 * d.x + d.w - p.x, p.y),
            _ => p,
        }
    }

    /// Which part of the crop frame is at `p`.
    pub fn crop_handle(&self, p: Point) -> Option<Handle> {
        let p = self.in_photo(p);
        let e = self.photo.as_ref()?.edit.as_ref()?;
        if e.tab != 0 {
            return None;
        }
        let d = self.edit_dest()?;
        let c = e.edits.crop;
        let (l, t, r, b) = (d.x + c.x as f32 * d.w, d.y + c.y as f32 * d.h, d.x + (c.x + c.w) as f32 * d.w, d.y + (c.y + c.h) as f32 * d.h);
        let near = |a: f32, b: f32| (a - b).abs() <= 14.0;
        let inside_x = p.x > l - 14.0 && p.x < r + 14.0;
        let inside_y = p.y > t - 14.0 && p.y < b + 14.0;
        if !(inside_x && inside_y) {
            return None;
        }
        Some(match (near(p.x, l), near(p.x, r), near(p.y, t), near(p.y, b)) {
            (true, _, true, _) => Handle::TopLeft,
            (_, true, true, _) => Handle::TopRight,
            (true, _, _, true) => Handle::BottomLeft,
            (_, true, _, true) => Handle::BottomRight,
            (true, _, _, _) => Handle::Left,
            (_, true, _, _) => Handle::Right,
            (_, _, true, _) => Handle::Top,
            (_, _, _, true) => Handle::Bottom,
            _ => Handle::Move,
        })
    }

    fn crop_drag(&mut self, p: Point) {
        let p = self.in_photo(p);
        let Some(d) = self.edit_dest() else { return };
        let (w, h) = self.edit_dims();
        self.edit_change(|e| {
            let Some((handle, start, from)) = e.drag else { return };
            let dx = ((p.x - start.x) / d.w.max(1.0)) as f64;
            let dy = ((p.y - start.y) / d.h.max(1.0)) as f64;
            let ratio = e.aspect.ratio(w, h).map(|r| frac_ratio(r, w, h));
            e.edits.crop = from.drag(handle, (dx, dy), 0.05, ratio);
            // The crop shows over the whole photo: no new preview needed.
        });
        if let Some(e) = self.photo.as_mut().and_then(|p| p.edit.as_mut()) {
            e.stale = e.tab != 0;
        }
    }

    // ---- The main loop's tick ----

    /// Moves playback on: shows the picture that is due, goes on to the
    /// next song at the end, runs the slideshow. Returns how long the loop
    /// may wait (ms) before calling again.
    pub fn tick(&mut self) -> u32 {
        let t = now();
        let mut wait = 250u32;
        let mut repaint = false;
        // Pictures.
        if let Some(p) = self.pv.player.as_ref() {
            if let Some(f) = p.take_frame() {
                self.upload_frame(f);
                repaint = true;
            }
            let p = self.pv.player.as_ref().unwrap();
            if let Some(due) = p.next_due() {
                wait = wait.min(((due * 1000.0) as u32).clamp(1, 50));
            } else if !p.paused() {
                wait = wait.min(if p.has_video() { 10 } else { 100 });
            }
            if !p.paused() {
                repaint |= !p.has_video() && t - self.pv.last_timeline > 0.25;
            }
            if let Some(e) = p.error() {
                if self.pv.error.is_none() {
                    self.pv.error = Some(e);
                    repaint = true;
                }
            }
            let ended = p.ended() && !p.paused();
            if t - self.pv.last_timeline > 0.25 {
                self.pv.last_timeline = t;
                if let Some(s) = &self.smtc {
                    if (t as u64) % 5 == 0 {
                        s.timeline(p.clock(), p.duration());
                    }
                }
            }
            if ended {
                if self.is_peek() {
                    if let Some(p) = &self.pv.player {
                        p.seek(0.0, true);
                    }
                } else {
                    self.next_track(true);
                }
                repaint = true;
            }
        }
        // An animated photo.
        if let Some(pv) = self.photo.as_mut() {
            if let Some(a) = &pv.anim {
                if let Some(f) = a.take_frame() {
                    pv.bmp = bitmap_premul(&self.gfx, &f.data, f.w, f.h);
                    repaint = true;
                }
                if a.ended() {
                    a.seek(0.0, true);
                }
                wait = wait.min(15);
            }
            if let Some(next) = pv.slideshow {
                if t >= next {
                    pv.slideshow = Some(t + self.raw.media.slideshow_secs.max(1) as f64);
                    self.photo_step(1);
                    repaint = true;
                } else {
                    wait = wait.min(((next - t) * 1000.0) as u32 + 1);
                }
            }
        }
        // The controls hide and the snackbar goes.
        if self.pv.controls_until > 0.0 && t > self.pv.controls_until && self.mode == Mode::Player {
            self.pv.controls_until = 0.0;
            repaint = true;
        }
        if let Some((_, until)) = &self.snack {
            if t > *until {
                self.snack = None;
                repaint = true;
            } else {
                wait = wait.min(((until - t) * 1000.0) as u32 + 1);
            }
        }
        let (on_repaint, on_wait) = self.online_tick(t);
        repaint |= on_repaint;
        wait = wait.min(on_wait);
        if self.tweens.running(t) {
            repaint = true;
            wait = wait.min(16);
        }
        if repaint {
            crate::paint::paint(self);
        }
        wait
    }

    // ---- Messages ----

    fn nc_hit(&self, lp: LPARAM) -> LRESULT {
        let def = unsafe { DefWindowProcW(self.hwnd, WM_NCHITTEST, WPARAM(0), lp) };
        let mut pt = POINT { x: x_of(lp), y: y_of(lp) };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let (cw, ch) = window::client_size(self.hwnd);
        let frameless = self.mini.is_some() || self.is_peek();
        if frameless {
            // Edges resize, the rest moves the window.
            let e = (6.0 * self.scale()) as i32;
            let (l, r, t, b) = (pt.x < e, pt.x >= cw as i32 - e, pt.y < e, pt.y >= ch as i32 - e);
            let ht = match (l, r, t, b) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, ..) => HTLEFT,
                (_, true, ..) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => 0,
            };
            if ht != 0 {
                return LRESULT(ht as isize);
            }
        } else if def.0 != HTCLIENT as isize {
            return def;
        }
        if self.fullscreen.is_some() {
            return LRESULT(HTCLIENT as isize);
        }
        let border = resize_border(self.hwnd);
        if !frameless && !unsafe { IsZoomed(self.hwnd).as_bool() } && pt.y < border {
            let corner = 2 * border;
            let ht = if pt.x < corner {
                HTTOPLEFT
            } else if pt.x >= cw as i32 - corner {
                HTTOPRIGHT
            } else {
                HTTOP
            };
            return LRESULT(ht as isize);
        }
        let s = self.scale();
        let p = Point::new(self.surface.mirror_x(pt.x as f32 / s), pt.y as f32 / s);
        let h = self.hit(p);
        let drag_area = if self.mini.is_some() {
            true
        } else if self.is_peek() {
            p.y < TOP_H
        } else {
            match self.mode {
                Mode::Library => p.y < TOP_H,
                Mode::Photo => p.y < TOP_H && self.photo.as_ref().is_none_or(|ph| ph.edit.is_none() || p.y < TOP_H),
                Mode::Player => p.y < TOP_H,
            }
        };
        if drag_area && self.menu.is_none() && self.dialog.is_none() && matches!(h, Hit::None) {
            LRESULT(HTCAPTION as isize)
        } else {
            LRESULT(HTCLIENT as isize)
        }
    }

    fn on_key(&mut self, vk: u16) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.last_input = now();
        self.pv.controls_until = now() + 3.0;
        if self.dialog.is_some() {
            let hwnd = self.hwnd;
            let r = self.dialog.as_mut().map(|d| d.field.key(hwnd, VIRTUAL_KEY(vk))).unwrap_or(TextInput::None);
            match r {
                TextInput::Submit => self.dialog_button(true),
                TextInput::Cancel => self.dialog_button(false),
                _ => {}
            }
            if vk == VK_RETURN.0 {
                self.dialog_button(true);
            } else if vk == VK_ESCAPE.0 {
                self.dialog_button(false);
            }
            self.invalidate();
            return true;
        }
        if self.menu.is_some() {
            if vk == VK_ESCAPE.0 {
                self.menu = None;
                self.invalidate();
            }
            return true;
        }
        if self.mode == Mode::Library && self.online_field_key(vk) {
            return true;
        }
        if self.search_focus && self.mode == Mode::Library {
            let hwnd = self.hwnd;
            match self.search.key(hwnd, VIRTUAL_KEY(vk)) {
                TextInput::Submit if self.is_online_view() => self.online_submit(),
                TextInput::None if vk == VK_RETURN.0 && self.is_online_view() => self.online_submit(),
                TextInput::Changed => self.refilter(),
                TextInput::Cancel => {
                    self.search_focus = false;
                    self.search.edit.set_text("");
                    self.refilter();
                }
                TextInput::None if vk == VK_ESCAPE.0 => self.search_focus = false,
                _ => {}
            }
            self.invalidate();
            return true;
        }
        let k = VIRTUAL_KEY(vk);
        // Quick Look.
        if self.is_peek() {
            match k {
                VK_SPACE | VK_ESCAPE => self.close(),
                VK_RETURN => self.peek_open_full(),
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => self.peek_nav(vk),
                _ => return false,
            }
            return true;
        }
        // Everywhere.
        match k {
            VK_MEDIA_PLAY_PAUSE => self.toggle_play(),
            VK_MEDIA_NEXT_TRACK => self.next_track(false),
            VK_MEDIA_PREV_TRACK => self.prev_track(),
            VK_F11 => self.toggle_fullscreen(),
            VK_ESCAPE if self.mini.is_some() => self.toggle_mini(),
            VK_ESCAPE if self.fullscreen.is_some() => self.toggle_fullscreen(),
            _ => {
                let handled = match self.mode {
                    Mode::Photo => self.photo_key(k, ctrl),
                    Mode::Player => self.player_key(k, ctrl, shift),
                    Mode::Library => self.library_key(k, ctrl),
                };
                if !handled {
                    return false;
                }
            }
        }
        self.invalidate();
        true
    }

    fn photo_key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        let editing = self.photo.as_ref().is_some_and(|p| p.edit.is_some());
        match k {
            VK_LEFT if !editing => self.photo_step(-1),
            VK_RIGHT if !editing => self.photo_step(1),
            VK_HOME if !editing => {
                if let Some(pv) = self.photo.as_mut() {
                    pv.at = 0;
                    pv.path = pv.siblings[0].clone();
                }
                self.load_photo();
            }
            VK_ADD | VK_OEM_PLUS => self.zoom(true),
            VK_SUBTRACT | VK_OEM_MINUS => self.zoom(false),
            VK_0 | VK_NUMPAD0 => self.activate(Hit::Tool(Tool::Fit)),
            VK_R if ctrl => self.activate(Hit::Tool(Tool::RotateRight)),
            VK_E if ctrl && !editing => self.start_edit(),
            VK_S if ctrl && editing => self.activate(Hit::Tool(Tool::Save)),
            VK_DELETE if !editing => self.delete_photo(),
            VK_F5 => self.activate(Hit::Tool(Tool::Slideshow)),
            VK_I if ctrl || !editing => self.activate(Hit::Tool(Tool::Info)),
            VK_ESCAPE if editing => self.activate(Hit::Tool(Tool::Cancel)),
            VK_ESCAPE => {
                if let Some(pv) = self.photo.as_mut() {
                    pv.slideshow = None;
                }
            }
            _ => return false,
        }
        true
    }

    fn player_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        match k {
            VK_SPACE | VK_K => self.toggle_play(),
            VK_LEFT => self.seek_by(if shift { -30.0 } else { -5.0 }),
            VK_RIGHT => self.seek_by(if shift { 30.0 } else { 5.0 }),
            VK_J => self.seek_by(-10.0),
            VK_L => self.seek_by(10.0),
            VK_UP => self.set_volume(self.volume + 0.05),
            VK_DOWN => self.set_volume(self.volume - 0.05),
            VK_M if ctrl => self.toggle_mini(),
            VK_M => self.toggle_mute(),
            VK_F => self.toggle_fullscreen(),
            VK_OEM_COMMA => self.frame_step(false),
            VK_OEM_PERIOD => self.frame_step(true),
            VK_OEM_4 => {
                let s = self.pv.player.as_ref().map(|p| p.speed()).unwrap_or(1.0);
                self.set_speed(media::step_speed(s, false));
            }
            VK_OEM_6 => {
                let s = self.pv.player.as_ref().map(|p| p.speed()).unwrap_or(1.0);
                self.set_speed(media::step_speed(s, true));
            }
            VK_C => self.cycle_subtitles(),
            VK_N => self.next_track(false),
            VK_P => self.prev_track(),
            VK_HOME => self.seek_by(-1e9),
            VK_BACK | VK_ESCAPE => {
                if self.came_from.is_some() || !self.lib.tracks.is_empty() {
                    self.mode = self.came_from.take().unwrap_or(Mode::Library);
                    self.ensure_library();
                }
            }
            _ => return false,
        }
        true
    }

    fn cycle_subtitles(&mut self) {
        let Some(p) = &self.pv.player else { return };
        // Off → each embedded track → each file → off.
        let mut options: Vec<Cmd> = vec![Cmd::SubOff];
        options.extend(p.info.of(crate::ff::StreamKind::Subtitle).iter().map(|s| Cmd::Sub(Some(s.index))));
        options.extend((0..self.pv.ext_subs.len()).map(Cmd::ExtSub));
        let cur = match (p.sub_stream(), self.pv.ext_sub) {
            (Some(i), _) => Cmd::Sub(Some(i)),
            (None, Some(n)) => Cmd::ExtSub(n),
            _ => Cmd::SubOff,
        };
        let at = options.iter().position(|o| *o == cur).unwrap_or(0);
        let next = options[(at + 1) % options.len()].clone();
        let label = match &next {
            Cmd::SubOff => tr("Subtitles off").to_string(),
            Cmd::Sub(Some(i)) => {
                let subs = p.info.of(crate::ff::StreamKind::Subtitle);
                let n = subs.iter().position(|s| s.index == *i).unwrap_or(0);
                tr_fmt("Subtitles: {name}", &[("name", &subs[n].label(n))])
            }
            Cmd::ExtSub(n) => tr_fmt("Subtitles: {name}", &[("name", &self.pv.ext_subs[*n].0)]),
            _ => String::new(),
        };
        self.run_cmd(next);
        self.snack(label);
    }

    fn library_key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        match k {
            VK_F if ctrl => self.search_focus = true,
            VK_E if ctrl => self.search_focus = true,
            VK_SPACE => self.toggle_play(),
            VK_BACK | VK_ESCAPE if self.detail.is_some() => self.activate(Hit::Back),
            VK_F5 => self.rescan(),
            VK_PRIOR => self.scroll_by(-self.body().h * 0.9),
            VK_NEXT => self.scroll_by(self.body().h * 0.9),
            _ => return false,
        }
        true
    }

    fn scroll_by(&mut self, dy: f32) {
        if let Some(pk) = self.peek.as_mut() {
            pk.scroll = (pk.scroll + dy).max(0.0);
        } else {
            self.scroll += dy;
            self.clamp_scroll();
        }
        self.invalidate();
    }

    fn on_char(&mut self, unit: u16) {
        if let Some(d) = self.dialog.as_mut() {
            d.field.char(unit);
            self.invalidate();
            return;
        }
        if self.mode == Mode::Library && self.online_field_char(unit) {
            return;
        }
        if self.mode == Mode::Library && !self.is_peek() {
            if !self.search_focus && unit >= 32 && unit != b' ' as u16 {
                self.search_focus = true;
            }
            if self.search_focus {
                if self.search.char(unit) == TextInput::Changed {
                    self.refilter();
                }
                self.invalidate();
            }
        }
    }

    fn on_inbox(&mut self) {
        for e in library::take() {
            match e {
                Event::Progress(done, total) => self.scanning = Some((done, total)),
                Event::Scanned(lib) => {
                    // Keep playlists and recents changed while scanning.
                    let (playlists, recent) = (self.lib.playlists.clone(), self.lib.recent.clone());
                    self.lib = lib;
                    self.lib.playlists = playlists;
                    self.lib.recent = recent;
                    library::save_library(&self.lib_file, &self.lib);
                    self.scanning = None;
                    self.art.clear();
                    self.art_pending.clear();
                    self.rebuild_lists();
                }
                Event::Art(key, photo) => {
                    let b = photo.and_then(|p| bitmap(&self.gfx, &p.px, p.w, p.h));
                    self.art.insert(key, b);
                }
                Event::Pages(pages) => {
                    let gfx = self.gfx.clone();
                    if let Some(pk) = self.peek.as_mut() {
                        let bmps = pages.iter().filter_map(|p| bitmap(&gfx, &p.px, p.w, p.h).map(|b| (b, p.w, p.h))).collect();
                        pk.content = PeekContent::Pages(bmps);
                    }
                }
                Event::Online(r) => self.online_reply(*r),
                Event::Text(t) => {
                    if let Some(pk) = self.peek.as_mut() {
                        pk.content = PeekContent::Text(t.lines().take(5000).map(str::to_string).collect());
                    }
                }
            }
        }
        self.invalidate();
    }

    fn on_copydata(&mut self, lp: LPARAM) {
        let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
        if cds.lpData.is_null() {
            return;
        }
        let units = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2) };
        let text = String::from_utf16_lossy(units);
        let files: Vec<PathBuf> = text.split('\0').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
        match cds.dwData {
            COPY_PEEK => {
                if let Some(f) = files.first() {
                    self.peek_show(f);
                }
            }
            _ => {
                if self.mini.is_some() && !files.is_empty() {
                    self.toggle_mini();
                }
                self.open(&files);
                unsafe {
                    if IsIconic(self.hwnd).as_bool() {
                        let _ = ShowWindow(self.hwnd, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(self.hwnd);
                }
            }
        }
    }

    pub fn theme_changed(&mut self) {
        self.raw = theme::load(self.cfg_path.as_deref());
        let (cfg, th) = theme::resolve(&self.raw);
        wex_win::backdrop::apply_window(self.hwnd, backdrop(&cfg), th.tokens.dark);
        self.surface.set_mirror(cfg.theme.rtl);
        self.cfg = cfg;
        self.theme = th;
        self.search.style = text(&self.theme, self.theme.font_size + 0.5);
        // The language may have changed (Settings › Shell › Language).
        self.search.placeholder = tr("Search songs, artists, albums").into();
        wex_win::uia::invalidate(self.hwnd);
        self.invalidate();
    }

    pub fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if msg == WM_NCHITTEST {
            return Some(self.nc_hit(lp));
        }
        if msg == peek_nav_message() {
            self.stats.peek_navs += 1;
            return Some(LRESULT(0));
        }
        let scale = self.scale();
        let pt = Point::new(self.surface.mirror_x(x_of(lp) as f32 / scale), y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => crate::paint::paint(self),
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let dpi = window::dpi_of_window(self.hwnd);
                    let _ = self.surface.resize(w, h, dpi);
                    self.clamp_scroll();
                    crate::paint::paint(self);
                }
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let (w, h) = window::client_size(self.hwnd);
                let _ = self.surface.resize(w, h, window::dpi_of_window(self.hwnd));
                self.invalidate();
            }
            WM_GETMINMAXINFO => {
                let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                let (mw, mh) = if self.mini.is_some() { (240.0, 80.0) } else { (480.0, 360.0) };
                mmi.ptMinTrackSize = POINT { x: (mw * scale) as i32, y: (mh * scale) as i32 };
            }
            WM_EXITSIZEMOVE => {
                self.dock_mini();
                // Moved to another screen: decode for its size.
                let (w, h) = self.max_video_size();
                if let Some(p) = &self.pv.player {
                    p.set_max_size(w, h);
                }
            }
            WM_ACTIVATE => {
                self.focused = loword(wp) != WA_INACTIVE;
                self.invalidate();
                return None;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.theme_changed();
                return None;
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                self.caret_on = !self.caret_on;
                if self.search_focus || self.dialog.is_some() {
                    self.invalidate();
                }
            }
            WM_MOUSEMOVE => {
                self.last_input = now();
                if self.mode == Mode::Player && self.pv.controls_until < now() + 2.5 {
                    self.pv.controls_until = now() + 2.5;
                    self.invalidate();
                }
                if let Some(h) = self.press {
                    match h {
                        Hit::Seek | Hit::Volume | Hit::Slider(_) => self.drag(h, pt, false),
                        Hit::Crop(_) => {
                            self.crop_drag(pt);
                        }
                        Hit::Canvas => {
                            let (w, h) = self.photo_size();
                            let c = self.canvas();
                            // The photo is the right way round in a mirrored window.
                            let flip = if self.surface.mirrored() { -1.0 } else { 1.0 };
                            if let Some(pv) = self.photo.as_mut() {
                                if let Some(last) = pv.pan {
                                    pv.view.pan(w, h, c, flip * (pt.x - last.x), pt.y - last.y);
                                    pv.pan = Some(pt);
                                }
                            }
                            self.invalidate();
                        }
                        _ => {}
                    }
                }
                let h = self.hit(pt);
                if let Some(m) = self.menu.as_mut() {
                    m.hover = if let Hit::Menu(i) = h { Some(i) } else { None };
                }
                if h != self.hover {
                    self.hover = h;
                    self.invalidate();
                    unsafe {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
            }
            WM_MOUSELEAVE => {
                self.hover = Hit::None;
                self.invalidate();
            }
            WM_SETCURSOR => {
                if loword(WPARAM(lp.0 as usize)) != HTCLIENT {
                    return None;
                }
                let cursor = match self.hover {
                    Hit::Search => IDC_IBEAM,
                    Hit::Crop(Handle::Move) => IDC_SIZEALL,
                    Hit::Crop(Handle::TopLeft | Handle::BottomRight) => IDC_SIZENWSE,
                    Hit::Crop(Handle::TopRight | Handle::BottomLeft) => IDC_SIZENESW,
                    Hit::Crop(Handle::Left | Handle::Right) => IDC_SIZEWE,
                    Hit::Crop(Handle::Top | Handle::Bottom) => IDC_SIZENS,
                    Hit::Canvas if self.photo.as_ref().is_some_and(|p| !p.view.fit) => IDC_HAND,
                    _ => IDC_ARROW,
                };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.last_input = now();
                unsafe {
                    SetCapture(self.hwnd);
                }
                let mut h = self.hit(pt);
                if self.menu.is_some() && !matches!(h, Hit::Menu(_)) {
                    self.menu = None;
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                if let Some(handle) = self.crop_handle(pt) {
                    if !matches!(h, Hit::Tool(_) | Hit::Aspect(_) | Hit::EditTab(_) | Hit::Slider(_)) {
                        h = Hit::Crop(handle);
                        let start = self.in_photo(pt);
                        if let Some(e) = self.photo.as_mut().and_then(|p| p.edit.as_mut()) {
                            e.drag = Some((handle, start, e.edits.crop));
                        }
                    }
                }
                if self.search_focus != (h == Hit::Search) {
                    self.search_focus = h == Hit::Search;
                }
                let field = if let Hit::On(crate::online::On::Field(i)) = h { Some(i) } else { None };
                if self.online.field_focus != field {
                    if self.online.field_focus.is_some() {
                        self.online_fields_done();
                    }
                    self.online.field_focus = field;
                }
                if let Some(i) = field {
                    let gfx = self.gfx.clone();
                    self.online.fields[i as usize].mouse_down(&gfx, pt, false, msg == WM_LBUTTONDBLCLK);
                }
                if h == Hit::Search {
                    let gfx = self.gfx.clone();
                    self.search.mouse_down(&gfx, pt, false, msg == WM_LBUTTONDBLCLK);
                }
                self.press = Some(h);
                match h {
                    Hit::Seek | Hit::Volume | Hit::Slider(_) => self.drag(h, pt, false),
                    Hit::Canvas if msg == WM_LBUTTONDBLCLK => {
                        self.press = None;
                        match self.mode {
                            Mode::Photo => self.toggle_fit(pt),
                            Mode::Player => self.toggle_fullscreen(),
                            _ => {}
                        }
                    }
                    Hit::Canvas => {
                        if let Some(pv) = self.photo.as_mut() {
                            pv.pan = Some(pt);
                        }
                    }
                    Hit::Row(i) if msg == WM_LBUTTONDBLCLK => {
                        self.press = None;
                        self.activate_row(i);
                    }
                    _ => {}
                }
                self.invalidate();
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.search.mouse_up();
                let h = self.hit(pt);
                match self.press.take() {
                    Some(p @ (Hit::Seek | Hit::Volume | Hit::Slider(_))) => self.drag(p, pt, true),
                    Some(Hit::Crop(_)) => {
                        if let Some(e) = self.photo.as_mut().and_then(|p| p.edit.as_mut()) {
                            e.drag = None;
                        }
                    }
                    Some(Hit::Canvas) => {
                        if let Some(pv) = self.photo.as_mut() {
                            pv.pan = None;
                        }
                        // A click on a playing video shows or hides the controls.
                        if self.mode == Mode::Player && h == Hit::Canvas {
                            self.toggle_play();
                        }
                    }
                    // Rows play on a double click (a single one only selects).
                    Some(Hit::Row(_)) => {}
                    Some(p) if p == h => self.activate(h),
                    _ => {}
                }
                self.invalidate();
            }
            WM_RBUTTONUP => {
                if let Hit::Row(i) = self.hit(pt) {
                    self.row_menu(i, pt);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) as u16 as i16) as f32 / 120.0;
                let mut p = POINT { x: x_of(lp), y: y_of(lp) };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                let at = Point::new(self.surface.mirror_x(p.x as f32 / scale), p.y as f32 / scale);
                if self.is_peek() && !matches!(self.peek.as_ref().map(|p| &p.content), Some(PeekContent::Photo)) {
                    self.scroll_by(-delta * 96.0);
                } else {
                    match self.mode {
                        Mode::Photo => self.zoom_at(1.25f32.powf(delta), at),
                        Mode::Player => self.set_volume(self.volume + delta * 0.05),
                        Mode::Library => self.scroll_by(-delta * 96.0),
                    }
                }
            }
            WM_XBUTTONUP => {
                let back = (wp.0 >> 16) & 0xFFFF == 1;
                if self.mode == Mode::Photo {
                    self.photo_step(if back { -1 } else { 1 });
                } else if self.mode == Mode::Library && back && self.detail.is_some() {
                    self.activate(Hit::Back);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.on_key(wp.0 as u16) {
                    return None;
                }
            }
            WM_CHAR => self.on_char(wp.0 as u16),
            WM_APPCOMMAND => {
                let cmd = ((lp.0 as u32 >> 16) & 0x0FFF) as u16;
                // APPCOMMAND_MEDIA_PLAY_PAUSE, _NEXTTRACK, _PREVIOUSTRACK.
                match cmd {
                    14 => self.toggle_play(),
                    11 => self.next_track(false),
                    12 => self.prev_track(),
                    _ => return None,
                }
                return Some(LRESULT(1));
            }
            smtc::WM_SMTC => match smtc::button(wp.0) {
                Some(smtc::Button::Play) | Some(smtc::Button::Pause) => self.toggle_play(),
                Some(smtc::Button::Next) => self.next_track(false),
                Some(smtc::Button::Previous) => self.prev_track(),
                Some(smtc::Button::Stop) => {
                    if let Some(p) = &self.pv.player {
                        p.set_paused(true);
                    }
                }
                None => {}
            },
            library::WM_INBOX => self.on_inbox(),
            WM_COPYDATA => {
                self.on_copydata(lp);
                return Some(LRESULT(1));
            }
            WM_SETFOCUS => unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_CARET, GetCaretBlinkTime(), None);
            },
            WM_KILLFOCUS => unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
            },
            WM_CLOSE => {
                crate::log("closing");
                if self.selftest.is_none() {
                    crate::exit_soon(0);
                }
                window::hide_at_once(self.hwnd);
                self.pv.player = None;
                if let Some(pv) = self.photo.as_mut() {
                    pv.anim = None;
                }
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            WM_DESTROY => {
                crate::log("window gone");
                wex_win::uia::forget(self.hwnd);
                unsafe { PostQuitMessage(0) };
            }
            wex_win::uia::WM_WEX_UIA => {
                for (_, id, action) in wex_win::uia::take_actions() {
                    crate::access::act(self, id, action);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// The subtitle files beside a video, parsed.
fn sidecar_subs(path: &Path) -> Vec<(String, Vec<Cue>)> {
    let Some(dir) = path.parent() else { return Vec::new() };
    let names: Vec<String> =
        std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    let video = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    subs::sidecars(&names, &video)
        .into_iter()
        .filter_map(|(name, label)| {
            let text = crate::peek::read_text(&dir.join(&name)).ok()?;
            let cues = subs::parse(&text);
            (!cues.is_empty()).then_some((label, cues))
        })
        .collect()
}

/// Straight BGRA as a Direct2D bitmap.
pub fn bitmap(gfx: &Gfx, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap1> {
    bitmap_premul(gfx, &image::premultiply(px), w, h)
}

/// Premultiplied (or opaque) BGRA as a Direct2D bitmap.
pub fn bitmap_premul(gfx: &Gfx, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap1> {
    let img = DecodedImage { width: w, height: h, stride: w * 4, pixels: px.to_vec(), source_size: (w, h) };
    gfx.bitmap_from_pixels(&img).ok()
}

/// Shrinks straight BGRA by `s` (box filter: fine for previews).
fn shrink(px: &[u8], w: u32, h: u32, s: f64) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = (((w as f64 * s) as u32).max(1), ((h as f64 * s) as u32).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let (y0, y1) = ((y as u64 * h as u64 / nh as u64) as u32, (((y + 1) as u64 * h as u64 / nh as u64) as u32).max(1));
        for x in 0..nw {
            let (x0, x1) = ((x as u64 * w as u64 / nw as u64) as u32, (((x + 1) as u64 * w as u64 / nw as u64) as u32).max(1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            let mut yy = y0;
            while yy < y1.max(y0 + 1) && yy < h {
                let mut xx = x0;
                while xx < x1.max(x0 + 1) && xx < w {
                    let o = ((yy * w + xx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += px[o + c] as u32;
                    }
                    n += 1;
                    xx += 1;
                }
                yy += 1;
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    (out, nw, nh)
}

/// Moves a file to the Recycle Bin.
fn recycle(path: &Path) -> bool {
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };
    let mut from = wide(&path.to_string_lossy());
    from.push(0); // Double-terminated.
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Opens the folder a file is in (wexplorer's file manager handles folders).
pub fn open_folder_of(path: &str) {
    let dir = Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    if dir.is_empty() {
        return;
    }
    let (op, d) = (wide("open"), wide(&dir));
    unsafe {
        ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(d.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// The message Quick Look sends its owner for the arrow keys.
pub fn peek_nav_message() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| {
        let n = wide("WexplorerPeekNav");
        unsafe { RegisterWindowMessageW(PCWSTR(n.as_ptr())) }
    })
}

/// The album grid: (columns, card width, card height).
pub fn grid(w: f32) -> (usize, f32, f32) {
    let cols = ((w + 16.0) / (176.0 + 16.0)).floor().max(1.0) as usize;
    let cw = (w - 16.0 * (cols as f32 - 1.0)) / cols as f32;
    (cols, cw, cw + 56.0)
}

fn round_corners(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ =
            DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
    }
}

fn backdrop(cfg: &Config) -> wex_core::config::Backdrop {
    if cfg.theme.high_contrast || cfg.theme.solid || cfg.theme.wallpaper_glass {
        wex_core::config::Backdrop::None
    } else {
        cfg.files.backdrop
    }
}

fn resize_border(hwnd: HWND) -> i32 {
    let dpi = window::dpi_of_window(hwnd);
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

fn nc_calc_size(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 == 0 {
        return None;
    }
    // The mini player and Quick Look have no frame at all.
    let frameless = with(|a| a.hwnd == hwnd && (a.mini.is_some() || a.is_peek() || a.fullscreen.is_some())).unwrap_or(false)
        || unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == 0 };
    if frameless && wp.0 != 0 {
        return Some(LRESULT(0));
    }
    unsafe {
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        let top = rect.top;
        let r = DefWindowProcW(hwnd, WM_NCCALCSIZE, wp, lp);
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        rect.top = top;
        if IsZoomed(hwnd).as_bool() {
            rect.top += resize_border(hwnd);
        }
        Some(if wp.0 == 0 { LRESULT(0) } else { r })
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCALCSIZE {
        if let Some(r) = nc_calc_size(hwnd, wp, lp) {
            return r;
        }
    }
    if msg == WM_GETOBJECT {
        if let Some(r) = wex_win::uia::on_getobject(hwnd, wp, lp) {
            return r;
        }
    }
    if msg == wex_win::uia::WM_WEX_UIA_CALL {
        return wex_win::uia::on_call(lp);
    }
    let r = with(|a| if a.hwnd == hwnd { a.message(msg, wp, lp) } else { None }).flatten();
    window::run_deferred();
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The window of an earlier copy (to hand files to).
pub fn existing(class: &str) -> Option<HWND> {
    let c = wide(class);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

/// Hands paths to another copy's window.
pub fn send_paths(to: HWND, kind: usize, paths: &[PathBuf]) -> bool {
    let mut data: Vec<u16> = Vec::new();
    for p in paths {
        data.extend(p.to_string_lossy().encode_utf16());
        data.push(0);
    }
    data.push(0);
    let cds = COPYDATASTRUCT { dwData: kind, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    unsafe {
        let mut res = 0usize;
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 3000, Some(&mut res)).0 != 0
    }
}
