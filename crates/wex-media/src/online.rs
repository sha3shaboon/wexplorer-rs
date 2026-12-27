//! The online pages: YouTube (search without an account; subscriptions,
//! playlists and liked videos with one), played natively through yt-dlp
//! and FFmpeg, its downloads, Spotify as a Connect remote, and the
//! accounts page where the keys and sign-ins live.
//!
//! Everything that waits on the network runs on a worker thread and comes
//! back through the library's inbox as a `Reply`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use wex_core::i18n::{tr, tr_fmt};

use wex_core::media::oauth::{Account, Accounts, Tokens, GOOGLE, SPOTIFY};
use wex_core::media::spotify::{self as sp, Command as SpCmd};
use wex_core::media::subs::{self, Cue};
use wex_core::media::yt::{self, Job, JobState, Keep};
use wex_win::textbox::{TextBox, TextInput};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use crate::app::{bitmap, now, App, Cmd, Hit, LibView, MenuEntry, Mode};
use crate::ff::{self, Info, Source};
use crate::image::{self, Photo};
use crate::library::{self, Event};
use crate::net;
use crate::player::Player;
use crate::ytdlp;

/// What a control on an online page does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    Tab(u8),
    /// 0 Google client ID, 1 its secret, 2 Spotify client ID.
    Field(u8),
    /// 0 Google, 1 Spotify.
    SignIn(u8),
    SignOut(u8),
    InstallTool,
    UpdateTool,
    Item(usize),
    /// Download a row: (row, audio only).
    Download(usize, bool),
    /// A download's buttons: 0 pause or resume, 1 cancel or remove, 2 show in folder.
    Job(usize, u8),
    DownloadLink,
    ClearDone,
    SpPlay,
    SpPrev,
    SpNext,
    SpShuffle,
    SpRepeat,
    SpDevices,
    SpVolume,
    Quality,
    /// Go to the accounts page.
    Accounts,
}

/// A row on a list page.
#[derive(Debug, Clone)]
pub enum Row {
    Video(yt::Entry),
    Channel(yt::Item),
    YtList(yt::Item),
    Track(sp::Track),
    /// A Spotify playlist (false) or album (true).
    SpList(sp::Item, bool),
}

impl Row {
    pub fn thumb(&self) -> &str {
        match self {
            Row::Video(e) => &e.thumbnail,
            Row::Channel(i) | Row::YtList(i) => &i.thumbnail,
            Row::Track(t) => &t.art,
            Row::SpList(i, _) => &i.art,
        }
    }
}

/// A page of rows (a tab's list, or what was opened from one).
#[derive(Debug, Clone, Default)]
pub struct ListPage {
    pub title: String,
    pub rows: Vec<Row>,
    pub loading: bool,
    pub error: Option<String>,
    /// Spotify: the playlist or album the rows are from.
    pub context: Option<String>,
    /// Which request filled it (late answers for another page are dropped).
    pub key: String,
}

impl ListPage {
    fn loading(title: &str, key: &str) -> ListPage {
        ListPage { title: title.into(), loading: true, key: key.into(), ..Default::default() }
    }
}

/// What a worker found.
pub enum Reply {
    Thumb(String, Option<Photo>),
    SignedIn(u8, Result<Account, String>),
    /// A token was refreshed: keep the account's new tokens.
    Refreshed(u8, Account),
    Tool(Result<(PathBuf, String), String>),
    ToolProgress(u64, u64),
    /// Rows for the page with this key.
    Rows(String, Result<Vec<Row>, String>),
    /// A video to play: its description, what to open, what is in it, subtitles.
    Resolved(String, Result<Box<Resolved>, String>),
    Job(u64, JobMsg),
    SpPlayer(Box<Result<(sp::Player, Vec<sp::Device>), String>>),
    SpDone(Result<(), String>),
}

pub struct Resolved {
    pub video: yt::Video,
    pub src: Source,
    pub info: Info,
    pub subs: Vec<(String, Vec<Cue>)>,
    pub height: u32,
}

pub enum JobMsg {
    Progress(u64, u64, f64, f64),
    Path(String),
    Error(String),
}

pub struct Online {
    pub file: PathBuf,
    pub acc: Accounts,
    pub fields: Vec<TextBox>,
    pub field_focus: Option<u8>,
    /// Sign-ins under way (0 Google, 1 Spotify).
    pub signing: [bool; 2],
    pub ytdlp: Option<PathBuf>,
    pub ytdlp_version: String,
    pub tool_busy: bool,
    pub tool_progress: Option<(u64, u64)>,
    pub tool_msg: String,
    pub yt_tab: u8,
    pub sp_tab: u8,
    /// Each service's pages: the tab's list, then what was opened from it.
    pub yt: Vec<ListPage>,
    pub sp: Vec<ListPage>,
    pub thumbs: HashMap<String, Option<ID2D1Bitmap1>>,
    thumb_pending: HashSet<String>,
    thumb_tx: Option<Sender<String>>,
    pub jobs: Vec<Job>,
    running: HashMap<u64, ytdlp::Running>,
    next_id: u64,
    pub sp_player: sp::Player,
    pub sp_devices: Vec<sp::Device>,
    pub sp_polled: f64,
    sp_polling: bool,
    /// What plays from YouTube: the list it was started from, and where.
    pub playing: Option<(Vec<yt::Entry>, usize)>,
    /// The video playing, kept to change its quality without asking again.
    pub current: Option<(yt::Video, u32)>,
    /// What is being opened (its key and title).
    pub resolving: Option<(String, String)>,
    /// Where to start what is being opened (a quality change).
    pub resolving_start: f64,
}

pub const ROW_YT: f32 = 76.0;
/// Where the rows start below the top of the YouTube and Spotify pages.
pub const YT_TOP: f32 = 56.0;
pub const SP_TOP: f32 = 224.0;

impl Online {
    pub fn new(file: PathBuf, style: wex_win::gfx::TextStyle) -> Online {
        let acc = net::load_accounts(&file);
        let mut fields: Vec<TextBox> = (0..3).map(|_| TextBox::new(style.clone())).collect();
        fields[0].placeholder = tr("Google OAuth client ID (Desktop app)").into();
        fields[1].placeholder = tr("Client secret").into();
        fields[2].placeholder = tr("Spotify app client ID").into();
        fields[0].edit.set_text(&acc.google_client_id);
        fields[1].edit.set_text(&acc.google_client_secret);
        fields[2].edit.set_text(&acc.spotify_client_id);
        let ytdlp = ytdlp::find();
        Online {
            file,
            acc,
            fields,
            field_focus: None,
            signing: [false; 2],
            ytdlp,
            ytdlp_version: String::new(),
            tool_busy: false,
            tool_progress: None,
            tool_msg: String::new(),
            yt_tab: 0,
            sp_tab: 0,
            yt: Vec::new(),
            sp: Vec::new(),
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_tx: None,
            jobs: Vec::new(),
            running: HashMap::new(),
            next_id: 1,
            sp_player: sp::Player::default(),
            sp_devices: Vec::new(),
            sp_polled: 0.0,
            sp_polling: false,
            playing: None,
            current: None,
            resolving: None,
            resolving_start: 0.0,
        }
    }

    pub fn page(&self, view: LibView) -> Option<&ListPage> {
        match view {
            LibView::YouTube => self.yt.last(),
            LibView::Spotify => self.sp.last(),
            _ => None,
        }
    }

    fn save(&mut self) {
        self.acc.google_client_id = self.fields[0].edit.text().trim().to_string();
        self.acc.google_client_secret = self.fields[1].edit.text().trim().to_string();
        self.acc.spotify_client_id = self.fields[2].edit.text().trim().to_string();
        net::save_accounts(&self.file, &self.acc);
    }

    fn page_mut(&mut self, key: &str) -> Option<&mut ListPage> {
        self.yt.iter_mut().chain(self.sp.iter_mut()).find(|p| p.key == key)
    }

    pub fn running_count(&self) -> usize {
        self.jobs.iter().filter(|j| j.state == JobState::Running).count()
    }
}

/// Runs `f` on a worker thread; its answer comes back through the inbox.
fn work(hwnd: isize, f: impl FnOnce() -> Reply + Send + 'static) {
    std::thread::spawn(move || {
        let r = f();
        library::post(hwnd, Event::Online(Box::new(r)));
    });
}

fn post(hwnd: isize, r: Reply) {
    library::post(hwnd, Event::Online(Box::new(r)));
}

/// What a worker needs to call an API as the signed-in account.
#[derive(Clone)]
struct Auth {
    svc: u8,
    id: String,
    secret: String,
    account: Account,
}

impl Auth {
    /// A fresh access token (a refreshed one is sent back to be kept).
    fn token(&mut self, hwnd: isize) -> Result<String, String> {
        let p = if self.svc == 0 { &GOOGLE } else { &SPOTIFY };
        let (t, changed) = net::fresh_token(p, &self.id, &self.secret, &mut self.account)?;
        if changed {
            post(hwnd, Reply::Refreshed(self.svc, self.account.clone()));
        }
        Ok(t)
    }

    fn get(&mut self, hwnd: isize, url: &str) -> Result<String, String> {
        let t = self.token(hwnd)?;
        let r = net::get(url, Some(&t))?;
        if r.status == 401 {
            return Err(tr("The account's sign-in has expired. Sign in again on the Accounts page.").into());
        }
        Ok(r.text())
    }

    /// A Spotify player request (204 and empty bodies are fine).
    fn send(&mut self, hwnd: isize, req: &sp::Request) -> Result<String, String> {
        let t = self.token(hwnd)?;
        let mut h = vec![("Authorization", format!("Bearer {t}"))];
        if !req.body.is_empty() {
            h.push(("Content-Type", "application/json".into()));
        }
        let r = net::request(req.method, &req.url, &h, req.body.as_bytes(), net::Sink::Memory)?;
        if r.ok() {
            return Ok(r.text());
        }
        let text = r.text();
        if r.status == 404 && text.contains("NO_ACTIVE_DEVICE") {
            return Err(tr("No Spotify device is active. Open Spotify on a device, or choose one under Devices.").into());
        }
        let msg = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()).map(str::to_string));
        Err(msg.unwrap_or_else(|| tr_fmt("Spotify answered {status}", &[("status", &r.status)])))
    }
}

/// Every page of a Data API list (up to `max_pages`).
fn yt_pages<T>(
    a: &mut Auth,
    hwnd: isize,
    path: &str,
    query: &str,
    max_pages: usize,
    parse: fn(&str) -> Result<yt::Page<T>, String>,
) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..max_pages {
        let json = a.get(hwnd, &yt::api_url(path, query, page.as_deref()))?;
        let p = parse(&json)?;
        out.extend(p.items);
        match p.next {
            Some(n) => page = Some(n),
            None => break,
        }
    }
    Ok(out)
}

fn sp_all<T>(
    a: &mut Auth,
    hwnd: isize,
    first: &str,
    max_pages: usize,
    parse: impl Fn(&str) -> Result<sp::Page<T>, String>,
) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    let mut url = Some(first.to_string());
    for _ in 0..max_pages {
        let Some(u) = url.take() else { break };
        let p = parse(&a.get(hwnd, &u)?)?;
        out.extend(p.items);
        url = p.next;
    }
    Ok(out)
}

/// Where downloads go.
pub fn videos_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Videos")
}

fn job_temp(id: u64) -> PathBuf {
    library::data_dir().join("download-parts").join(id.to_string())
}

impl App {
    fn hwnd_isize(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn is_online_view(&self) -> bool {
        matches!(self.lib_view, LibView::YouTube | LibView::Spotify | LibView::Downloads | LibView::Accounts)
    }

    fn auth(&self, svc: u8) -> Option<Auth> {
        let o = &self.online;
        let account = if svc == 0 { o.acc.google.clone() } else { o.acc.spotify.clone() }?;
        Some(Auth {
            svc,
            id: if svc == 0 { o.acc.google_client_id.clone() } else { o.acc.spotify_client_id.clone() },
            secret: if svc == 0 { o.acc.google_client_secret.clone() } else { String::new() },
            account,
        })
    }

    /// Called when an online page opens.
    pub fn online_opened(&mut self) {
        match self.lib_view {
            LibView::YouTube if self.online.yt.is_empty() => self.yt_tab(0),
            LibView::Spotify => {
                if self.online.sp.is_empty() && self.online.acc.spotify.is_some() {
                    self.sp_tab(0);
                }
                self.sp_poll();
            }
            LibView::Accounts if self.online.ytdlp_version.is_empty() => {
                if let Some(exe) = self.online.ytdlp.clone() {
                    work(self.hwnd_isize(), move || match ytdlp::version(&exe) {
                        Some(v) => Reply::Tool(Ok((exe, v))),
                        None => Reply::Tool(Err(tr("yt-dlp doesn't run").into())),
                    });
                }
            }
            _ => {}
        }
    }

    // ---- Thumbnails ----

    pub fn thumb(&mut self, url: &str) -> Option<ID2D1Bitmap1> {
        if url.is_empty() {
            return None;
        }
        if let Some(b) = self.online.thumbs.get(url) {
            return b.clone();
        }
        if self.online.thumb_pending.insert(url.to_string()) {
            if self.online.thumb_tx.is_none() {
                let (tx, rx) = channel::<String>();
                let hwnd = self.hwnd_isize();
                std::thread::spawn(move || {
                    while let Ok(u) = rx.recv() {
                        let photo = net::get(&u, None).ok().filter(|r| r.ok()).and_then(|r| image::load_bytes(&r.body, 360));
                        post(hwnd, Reply::Thumb(u, photo));
                    }
                });
                self.online.thumb_tx = Some(tx);
            }
            if let Some(tx) = &self.online.thumb_tx {
                let _ = tx.send(url.to_string());
            }
        }
        None
    }

    // ---- Replies ----

    pub fn online_reply(&mut self, r: Reply) {
        match r {
            Reply::Thumb(url, photo) => {
                let b = photo.and_then(|p| bitmap(&self.gfx, &p.px, p.w, p.h));
                self.online.thumbs.insert(url, b);
            }
            Reply::SignedIn(svc, res) => {
                self.online.signing[svc as usize] = false;
                match res {
                    Ok(a) => {
                        let name = a.name.clone();
                        if svc == 0 {
                            self.online.acc.google = Some(a);
                        } else {
                            self.online.acc.spotify = Some(a);
                        }
                        self.online.save();
                        self.snack(tr_fmt("Signed in as {name}", &[("name", &name)]));
                        if svc == 1 {
                            self.online.sp.clear();
                        } else {
                            self.online.yt.clear();
                        }
                    }
                    Err(e) => self.snack(e),
                }
            }
            Reply::Refreshed(svc, a) => {
                if svc == 0 {
                    self.online.acc.google = Some(a);
                } else {
                    self.online.acc.spotify = Some(a);
                }
                self.online.save();
            }
            Reply::Tool(res) => {
                self.online.tool_busy = false;
                self.online.tool_progress = None;
                match res {
                    Ok((exe, v)) => {
                        self.online.ytdlp = Some(exe);
                        self.online.ytdlp_version = v;
                    }
                    Err(e) => self.online.tool_msg = e,
                }
            }
            Reply::ToolProgress(d, t) => self.online.tool_progress = Some((d, t)),
            Reply::Rows(key, res) => {
                if let Some(p) = self.online.page_mut(&key) {
                    p.loading = false;
                    match res {
                        Ok(rows) => p.rows = rows,
                        Err(e) => p.error = Some(e),
                    }
                }
                self.clamp_scroll();
            }
            Reply::Resolved(key, res) => {
                if self.online.resolving.as_ref().map(|r| &r.0) != Some(&key) {
                    return;
                }
                self.online.resolving = None;
                let start = std::mem::take(&mut self.online.resolving_start);
                match res {
                    Ok(r) => self.play_resolved(*r, start),
                    Err(e) => {
                        crate::log(&format!("can't open {key}: {e}"));
                        self.snack(e);
                    }
                }
            }
            Reply::Job(id, msg) => self.job_msg(id, msg),
            Reply::SpPlayer(res) => {
                self.online.sp_polling = false;
                self.online.sp_polled = now();
                match *res {
                    Ok((p, d)) => {
                        self.online.sp_player = p;
                        self.online.sp_devices = d;
                    }
                    Err(e) => crate::log(&format!("Spotify player: {e}")),
                }
            }
            Reply::SpDone(res) => {
                if let Err(e) = res {
                    self.snack(e);
                }
                // Spotify takes a moment to show the change.
                self.online.sp_polled = now() - 2.4;
            }
        }
        self.invalidate();
    }

    // ---- Accounts ----

    pub fn sign_in(&mut self, svc: u8) {
        self.online.save();
        if self.online.signing[svc as usize] {
            return;
        }
        let (id, secret) = if svc == 0 {
            (self.online.acc.google_client_id.clone(), self.online.acc.google_client_secret.clone())
        } else {
            (self.online.acc.spotify_client_id.clone(), String::new())
        };
        if id.is_empty() {
            self.snack(if svc == 0 { tr("Enter your Google client ID first.") } else { tr("Enter your Spotify client ID first.") });
            return;
        }
        self.online.signing[svc as usize] = true;
        self.snack(tr("Finish signing in in your browser."));
        work(self.hwnd_isize(), move || {
            let p = if svc == 0 { &GOOGLE } else { &SPOTIFY };
            let res = net::sign_in(p, &id, &secret).map(|tokens| {
                let name = account_name(svc, &tokens).unwrap_or_default();
                Account { tokens, name }
            });
            Reply::SignedIn(svc, res)
        });
    }

    pub fn sign_out(&mut self, svc: u8) {
        if svc == 0 {
            self.online.acc.google = None;
            self.online.yt.clear();
        } else {
            self.online.acc.spotify = None;
            self.online.sp.clear();
            self.online.sp_player = sp::Player::default();
            self.online.sp_devices.clear();
        }
        self.online.save();
        self.invalidate();
    }

    pub fn install_tool(&mut self, update: bool) {
        if self.online.tool_busy {
            return;
        }
        self.online.tool_busy = true;
        self.online.tool_msg.clear();
        let hwnd = self.hwnd_isize();
        let exe = self.online.ytdlp.clone();
        work(hwnd, move || {
            let res = match (update, exe) {
                (true, Some(exe)) => ytdlp::update(&exe).map(|_| exe),
                _ => ytdlp::install(&|d, t| post(hwnd, Reply::ToolProgress(d, t))),
            };
            Reply::Tool(res.and_then(|exe| ytdlp::version(&exe).map(|v| (exe, v)).ok_or_else(|| tr("yt-dlp doesn't run").to_string())))
        });
    }

    // ---- YouTube ----

    pub fn yt_tab(&mut self, tab: u8) {
        self.online.yt_tab = tab;
        self.scroll = 0.0;
        let key = format!("yt-tab-{tab}-{}", now());
        match tab {
            0 => {
                // Search: what was last searched for stays.
                let keep = self.online.yt.first().filter(|p| p.key.starts_with("yt-search")).cloned();
                self.online.yt =
                    vec![keep.unwrap_or_else(|| ListPage { title: "Search".into(), key: "yt-search".into(), ..Default::default() })];
            }
            _ => {
                let Some(mut a) = self.auth(0) else {
                    self.online.yt = vec![ListPage {
                        title: String::new(),
                        error: Some(
                            tr("Sign in with Google on the Accounts page to see your subscriptions, playlists and liked videos.").into(),
                        ),
                        key,
                        ..Default::default()
                    }];
                    return;
                };
                let title = [tr("Search"), tr("Subscriptions"), tr("Playlists"), tr("Liked videos")][tab.min(3) as usize];
                self.online.yt = vec![ListPage::loading(title, &key)];
                let hwnd = self.hwnd_isize();
                work(hwnd, move || {
                    let rows = match tab {
                        1 => yt_pages(&mut a, hwnd, "subscriptions", "part=snippet&mine=true&order=alphabetical", 4, yt::subscriptions)
                            .map(|v| v.into_iter().map(Row::Channel).collect()),
                        2 => yt_pages(&mut a, hwnd, "playlists", "part=snippet,contentDetails&mine=true", 4, yt::playlists)
                            .map(|v| v.into_iter().map(Row::YtList).collect()),
                        _ => a
                            .get(hwnd, &yt::api_url("channels", "part=contentDetails&mine=true", None))
                            .and_then(|j| yt::related_playlists(&j))
                            .and_then(|(likes, _)| {
                                let id = likes.unwrap_or_else(|| "LL".into());
                                yt_pages(
                                    &mut a,
                                    hwnd,
                                    "playlistItems",
                                    &format!("part=snippet&playlistId={}", wex_core::media::oauth::encode(&id)),
                                    4,
                                    yt::playlist_items,
                                )
                            })
                            .map(|v| v.into_iter().map(Row::Video).collect()),
                    };
                    Reply::Rows(key, rows)
                });
            }
        }
        self.invalidate();
    }

    /// Enter in the search field on the YouTube page: a link plays, words search.
    pub fn yt_search(&mut self, q: &str) {
        let q = q.trim().to_string();
        if q.is_empty() {
            return;
        }
        if yt::video_id(&q).is_some() || q.starts_with("http") {
            self.play_link(&q);
            return;
        }
        let Some(exe) = self.need_tool() else { return };
        self.online.yt_tab = 0;
        let key = format!("yt-search-{}", now());
        self.online.yt = vec![ListPage::loading(&tr_fmt("Results for “{q}”", &[("q", &q)]), &key)];
        self.scroll = 0.0;
        work(self.hwnd_isize(), move || {
            let rows =
                ytdlp::run(&exe, &yt::search_args(&q, 30)).and_then(|j| yt::entries(&j)).map(|v| v.into_iter().map(Row::Video).collect());
            Reply::Rows(key, rows)
        });
        self.invalidate();
    }

    fn need_tool(&mut self) -> Option<PathBuf> {
        if self.online.ytdlp.is_none() {
            self.online.ytdlp = ytdlp::find();
        }
        if self.online.ytdlp.is_none() {
            self.snack(tr("YouTube needs yt-dlp. Install it on the Accounts page."));
        }
        self.online.ytdlp.clone()
    }

    fn open_yt(&mut self, title: &str, rows: impl FnOnce(&mut Auth, isize) -> Result<Vec<Row>, String> + Send + 'static) {
        let Some(mut a) = self.auth(0) else { return };
        let key = format!("yt-open-{}", now());
        self.online.yt.push(ListPage::loading(title, &key));
        self.scroll = 0.0;
        let hwnd = self.hwnd_isize();
        work(hwnd, move || Reply::Rows(key, rows(&mut a, hwnd)));
    }

    pub fn online_row(&mut self, i: usize) {
        let Some(page) = self.online.page(self.lib_view).cloned() else { return };
        let Some(row) = page.rows.get(i).cloned() else { return };
        match row {
            Row::Video(_) => {
                let list: Vec<yt::Entry> =
                    page.rows.iter().filter_map(|r| if let Row::Video(e) = r { Some(e.clone()) } else { None }).collect();
                let at = page.rows[..i].iter().filter(|r| matches!(r, Row::Video(_))).count();
                self.online.playing = Some((list, at));
                self.play_entry();
            }
            Row::Channel(c) => {
                let id = c.id.clone();
                self.open_yt(&c.title, move |a, hwnd| {
                    let j = a.get(hwnd, &yt::api_url("channels", &format!("part=contentDetails&id={id}"), None))?;
                    let (_, uploads) = yt::related_playlists(&j)?;
                    let up = uploads.ok_or(tr("This channel has no uploads list."))?;
                    yt_pages(a, hwnd, "playlistItems", &format!("part=snippet&playlistId={up}"), 2, yt::playlist_items)
                        .map(|v| v.into_iter().map(Row::Video).collect())
                });
            }
            Row::YtList(pl) => {
                let id = pl.id.clone();
                self.open_yt(&pl.title, move |a, hwnd| {
                    yt_pages(a, hwnd, "playlistItems", &format!("part=snippet&playlistId={id}"), 4, yt::playlist_items)
                        .map(|v| v.into_iter().map(Row::Video).collect())
                });
            }
            Row::Track(t) => {
                let cmd = match &page.context {
                    Some(ctx) => SpCmd::PlayContext { context: ctx.clone(), offset: Some(t.uri.clone()) },
                    None => SpCmd::PlayTracks(
                        page.rows[i..]
                            .iter()
                            .filter_map(|r| if let Row::Track(t) = r { Some(t.uri.clone()) } else { None })
                            .take(50)
                            .collect(),
                    ),
                };
                self.sp_send(cmd);
            }
            Row::SpList(item, album) => self.sp_open(item, album),
        }
        self.invalidate();
    }

    pub fn online_back(&mut self) {
        let stack = if self.lib_view == LibView::Spotify { &mut self.online.sp } else { &mut self.online.yt };
        if stack.len() > 1 {
            stack.pop();
        }
        self.scroll = 0.0;
        self.invalidate();
    }

    /// Plays the entry `playing` points at.
    fn play_entry(&mut self) {
        let Some((list, at)) = &self.online.playing else { return };
        let Some(e) = list.get(*at).cloned() else { return };
        self.resolve(&yt::watch_url(&e.id), &e.title);
    }

    pub fn play_link(&mut self, url: &str) {
        self.online.playing = None;
        self.resolve(url, url);
    }

    /// Asks yt-dlp for a video's streams, then plays them.
    fn resolve(&mut self, url: &str, title: &str) {
        let Some(exe) = self.need_tool() else { return };
        let key = format!("{url}#{}", now());
        self.online.resolving = Some((key.clone(), title.to_string()));
        let height = self.raw.media.online_quality.max(144);
        let subs_on = self.raw.media.subtitles;
        let url = url.to_string();
        work(self.hwnd_isize(), move || {
            let res = (|| {
                let video = yt::Video::parse(&ytdlp::run(&exe, &yt::info_args(&url))?)?;
                if video.live {
                    return Err(tr("Live streams aren't supported yet.").to_string());
                }
                resolve_streams(video, height, subs_on)
            })();
            Reply::Resolved(key, res.map(Box::new))
        });
        self.invalidate();
    }

    /// Plays what yt-dlp found, from `start` seconds.
    pub fn play_resolved(&mut self, r: Resolved, start: f64) {
        self.pv.player = None;
        self.pv.bmp = None;
        self.pv.sub_bmps.clear();
        self.pv.frames = 0;
        self.pv.error = None;
        self.pv.scrub = None;
        let max = self.max_video_size();
        match Player::start(r.src.clone(), r.info, start, false, self.volume, self.muted, max) {
            Ok(p) => {
                self.pv.title = r.video.title.clone();
                self.pv.artist = r.video.channel.clone();
                self.pv.album = "YouTube".into();
                self.pv.cover = None;
                self.pv.art = None;
                if !p.has_video() {
                    self.pv.art = self.online.thumbs.get(&r.video.thumbnail).cloned().flatten();
                }
                self.pv.ext_subs = r.subs;
                self.pv.ext_sub = if self.raw.media.subtitles && !self.pv.ext_subs.is_empty() { Some(0) } else { None };
                if let Some(s) = &self.smtc {
                    s.set(!p.has_video(), &self.pv.title, &self.pv.artist, "YouTube", None);
                    s.status(Some(true));
                }
                self.pv.player = Some(p);
                self.pv.controls_until = now() + 3.0;
                if self.mode != Mode::Player {
                    self.came_from = Some(self.mode);
                }
                self.mode = Mode::Player;
                let t = format!("{} - {}", self.pv.title, self.pv.artist);
                self.set_title(&t);
                crate::log(&format!("playing {} ({}p)", r.video.url, r.height));
                self.online.current = Some((r.video, r.height));
            }
            Err(e) => {
                crate::log(&format!("can't play {}: {e}", r.video.url));
                self.snack(tr_fmt("This video can't be played. {error}", &[("error", &e)]));
            }
        }
        self.invalidate();
    }

    /// Next or previous in the YouTube list playing; false when there is none.
    pub fn online_step(&mut self, delta: i32) -> bool {
        let Some((list, at)) = self.online.playing.as_mut() else { return false };
        let n = *at as i64 + delta as i64;
        if n < 0 || n >= list.len() as i64 {
            return false;
        }
        *at = n as usize;
        self.play_entry();
        true
    }

    pub fn quality_menu(&mut self, at: wex_core::Point) {
        let Some((v, h)) = &self.online.current else { return };
        let items = yt::heights(&v.formats)
            .into_iter()
            .map(|x| MenuEntry { label: format!("{x}p"), cmd: Some(Cmd::Quality(x)), checked: x == *h })
            .chain(std::iter::once(MenuEntry { label: tr("Audio only").into(), cmd: Some(Cmd::Quality(0)), checked: *h == 0 }))
            .collect();
        self.open_menu(items, at);
    }

    /// Plays the current video at another height (0: sound only), from where it is.
    pub fn set_quality(&mut self, h: u32) {
        let Some((video, _)) = self.online.current.clone() else { return };
        let at = self.pv.player.as_ref().map(|p| p.clock()).unwrap_or(0.0);
        let subs = std::mem::take(&mut self.pv.ext_subs);
        let key = format!("quality#{}", now());
        self.online.resolving = Some((key.clone(), video.title.clone()));
        work(self.hwnd_isize(), move || {
            let res = resolve_streams_at(video, h, subs).map(Box::new);
            Reply::Resolved(key, res)
        });
        self.online.resolving_start = at;
    }

    // ---- Downloads ----

    pub fn download_row(&mut self, i: usize, audio: bool) {
        let Some(Row::Video(e)) = self.online.page(self.lib_view).and_then(|p| p.rows.get(i)).cloned() else { return };
        self.add_download(&yt::watch_url(&e.id), &e.title, audio);
    }

    pub fn add_download(&mut self, url: &str, title: &str, audio: bool) {
        if self.need_tool().is_none() {
            return;
        }
        let keep = if audio { Keep::Audio } else { Keep::Video(self.raw.media.download_quality) };
        let id = self.online.next_id;
        self.online.next_id += 1;
        self.online.jobs.push(Job::new(id, url, title, keep));
        self.snack(tr_fmt("Downloading “{title}”", &[("title", &title)]));
        self.start_jobs();
    }

    fn start_jobs(&mut self) {
        while let Some(i) = yt::next_job(&self.online.jobs, 2) {
            let Some(exe) = self.online.ytdlp.clone() else { return };
            let job = &mut self.online.jobs[i];
            let dir = match (&self.selftest, job.keep) {
                // A self-test keeps what it downloads in its own folder.
                (Some(t), Keep::Audio) => t.join("downloads").join("music"),
                (Some(t), Keep::Video(_)) => t.join("downloads").join("videos"),
                (None, Keep::Audio) => self.lib_dir.clone(),
                (None, Keep::Video(_)) => videos_dir(),
            };
            let ffdir = ytdlp::ffmpeg_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let mut args = yt::download_args(&job.url, job.keep, &dir.to_string_lossy(), &ffdir);
            let temp = job_temp(job.id);
            let _ = std::fs::create_dir_all(&temp);
            args.insert(0, format!("temp:{}", temp.display()));
            args.insert(0, "-P".into());
            if ffdir.is_empty() {
                args.retain(|a| a != "--ffmpeg-location");
            }
            let (hwnd, id) = (self.hwnd.0 as isize, job.id);
            job.state = JobState::Running;
            match ytdlp::Running::start(&exe, &args, move |line| match yt::parse_line(line) {
                yt::Line::Progress { done, total, speed, eta } => post(hwnd, Reply::Job(id, JobMsg::Progress(done, total, speed, eta))),
                yt::Line::Done(p) => post(hwnd, Reply::Job(id, JobMsg::Path(p))),
                yt::Line::Error(e) => post(hwnd, Reply::Job(id, JobMsg::Error(e))),
                yt::Line::Other => {}
            }) {
                Ok(r) => {
                    self.online.running.insert(id, r);
                }
                Err(e) => job.state = JobState::Failed(e),
            }
        }
    }

    fn job_msg(&mut self, id: u64, msg: JobMsg) {
        let Some(job) = self.online.jobs.iter_mut().find(|j| j.id == id) else { return };
        match msg {
            JobMsg::Progress(d, t, s, e) if job.state == JobState::Running => job.progress(d, t, s, e),
            JobMsg::Progress(..) => {}
            JobMsg::Path(p) => job.state = JobState::Done(p),
            JobMsg::Error(e) => {
                if job.state == JobState::Running {
                    job.state = JobState::Failed(e);
                }
            }
        }
    }

    /// Notices downloads that ended (called from the tick).
    pub fn poll_jobs(&mut self) -> bool {
        let mut ended = Vec::new();
        for (id, r) in self.online.running.iter_mut() {
            if let Some(ok) = r.finished() {
                ended.push((*id, ok));
            }
        }
        if ended.is_empty() {
            return false;
        }
        let mut music = false;
        for (id, ok) in ended {
            self.online.running.remove(&id);
            let _ = std::fs::remove_dir_all(job_temp(id));
            let Some(job) = self.online.jobs.iter_mut().find(|j| j.id == id) else { continue };
            match (&job.state, ok) {
                (JobState::Done(_), _) => {}
                (JobState::Running, true) => job.state = JobState::Done(String::new()),
                (JobState::Running, false) => job.state = JobState::Failed(tr("yt-dlp stopped").into()),
                _ => {}
            }
            if let JobState::Done(p) = &job.state {
                crate::log(&format!("downloaded {}", p));
                music |= job.keep == Keep::Audio;
                let t = job.title.clone();
                self.snack(tr_fmt("Downloaded “{title}”", &[("title", &t)]));
            }
        }
        if music {
            self.rescan();
        }
        self.start_jobs();
        true
    }

    pub fn job_button(&mut self, i: usize, b: u8) {
        let Some(job) = self.online.jobs.get(i) else { return };
        let id = job.id;
        match (b, job.state.clone()) {
            (0, JobState::Running | JobState::Queued) => {
                if let Some(mut r) = self.online.running.remove(&id) {
                    r.stop();
                }
                self.online.jobs[i].state = JobState::Paused;
                self.start_jobs();
            }
            (0, JobState::Paused | JobState::Failed(_)) => {
                self.online.jobs[i].state = JobState::Queued;
                self.start_jobs();
            }
            (1, _) => {
                if let Some(mut r) = self.online.running.remove(&id) {
                    r.stop();
                }
                let _ = std::fs::remove_dir_all(job_temp(id));
                self.online.jobs.remove(i);
                self.start_jobs();
            }
            (2, JobState::Done(p)) if !p.is_empty() => crate::app::open_folder_of(&p),
            _ => {}
        }
        self.invalidate();
    }

    pub fn clear_done(&mut self) {
        self.online.jobs.retain(|j| !matches!(j.state, JobState::Done(_)));
        self.invalidate();
    }

    // ---- Spotify ----

    pub fn sp_tab(&mut self, tab: u8) {
        self.online.sp_tab = tab;
        self.scroll = 0.0;
        let Some(mut a) = self.auth(1) else {
            self.online.sp.clear();
            return;
        };
        let key = format!("sp-tab-{tab}-{}", now());
        let title = [tr("Playlists"), tr("Liked songs"), tr("Albums")][tab.min(2) as usize];
        let mut page = ListPage::loading(title, &key);
        if tab == 1 {
            page.context = None;
        }
        self.online.sp = vec![page];
        let hwnd = self.hwnd_isize();
        work(hwnd, move || {
            let rows = match tab {
                0 => sp_all(&mut a, hwnd, &format!("{}/me/playlists?limit=50", sp::API), 4, sp::playlists)
                    .map(|v| v.into_iter().map(|i| Row::SpList(i, false)).collect()),
                1 => sp_all(&mut a, hwnd, &format!("{}/me/tracks?limit=50", sp::API), 6, sp::saved_tracks)
                    .map(|v| v.into_iter().map(Row::Track).collect()),
                _ => sp_all(&mut a, hwnd, &format!("{}/me/albums?limit=50", sp::API), 4, sp::saved_albums)
                    .map(|v| v.into_iter().map(|i| Row::SpList(i, true)).collect()),
            };
            Reply::Rows(key, rows)
        });
        self.invalidate();
    }

    pub fn sp_search(&mut self, q: &str) {
        let q = q.trim().to_string();
        let Some(mut a) = self.auth(1) else {
            self.snack(tr("Sign in to Spotify on the Accounts page first."));
            return;
        };
        if q.is_empty() {
            return;
        }
        let key = format!("sp-search-{}", now());
        self.online.sp.truncate(1);
        self.online.sp.push(ListPage::loading(&tr_fmt("Results for “{q}”", &[("q", &q)]), &key));
        self.scroll = 0.0;
        let hwnd = self.hwnd_isize();
        work(hwnd, move || {
            let rows = a.get(hwnd, &sp::search_url(&q)).and_then(|j| sp::search(&j)).map(|f| {
                let mut rows: Vec<Row> = f.tracks.into_iter().map(Row::Track).collect();
                rows.extend(f.albums.into_iter().map(|i| Row::SpList(i, true)));
                rows.extend(f.playlists.into_iter().map(|i| Row::SpList(i, false)));
                rows
            });
            Reply::Rows(key, rows)
        });
        self.invalidate();
    }

    fn sp_open(&mut self, item: sp::Item, album: bool) {
        let Some(mut a) = self.auth(1) else { return };
        let key = format!("sp-open-{}", now());
        let mut page = ListPage::loading(&item.name, &key);
        page.context = Some(item.uri.clone());
        self.online.sp.push(page);
        self.scroll = 0.0;
        let hwnd = self.hwnd_isize();
        work(hwnd, move || {
            let rows = if album {
                sp_all(&mut a, hwnd, &format!("{}/albums/{}/tracks?limit=50", sp::API, item.id), 4, |j| sp::album_tracks(j, &item))
            } else {
                sp_all(&mut a, hwnd, &format!("{}/playlists/{}/tracks?limit=100", sp::API, item.id), 4, sp::saved_tracks)
            };
            Reply::Rows(key, rows.map(|v| v.into_iter().map(Row::Track).collect()))
        });
    }

    pub fn sp_poll(&mut self) {
        if self.online.sp_polling {
            return;
        }
        let Some(mut a) = self.auth(1) else { return };
        self.online.sp_polling = true;
        let hwnd = self.hwnd_isize();
        work(hwnd, move || {
            let res = (|| {
                let p = sp::player(&a.get(hwnd, &format!("{}/me/player?additional_types=episode", sp::API))?)?;
                let d = sp::devices(&a.get(hwnd, &format!("{}/me/player/devices", sp::API))?)?;
                Ok((p, d))
            })();
            Reply::SpPlayer(Box::new(res))
        });
    }

    pub fn sp_send(&mut self, cmd: SpCmd) {
        let Some(mut a) = self.auth(1) else {
            self.snack(tr("Sign in to Spotify on the Accounts page first."));
            return;
        };
        // Show the change at once; the next poll confirms it.
        let pl = &mut self.online.sp_player;
        match &cmd {
            SpCmd::Pause => pl.playing = false,
            SpCmd::Resume => pl.playing = true,
            SpCmd::Shuffle(s) => pl.shuffle = *s,
            SpCmd::Repeat(r) => pl.repeat = r.clone(),
            SpCmd::Volume(v) => {
                if let Some(d) = pl.device.as_mut() {
                    d.volume = Some(*v);
                }
            }
            _ => {}
        }
        let device = pl.device.as_ref().map(|d| d.id.clone()).filter(|d| !d.is_empty());
        let req = cmd.request(if matches!(cmd, SpCmd::Transfer(_)) { None } else { device.as_deref() });
        let hwnd = self.hwnd_isize();
        work(hwnd, move || Reply::SpDone(a.send(hwnd, &req).map(|_| ())));
        self.invalidate();
    }

    pub fn sp_button(&mut self, b: On) {
        let pl = self.online.sp_player.clone();
        match b {
            On::SpPlay => self.sp_send(if pl.playing { SpCmd::Pause } else { SpCmd::Resume }),
            On::SpNext => self.sp_send(SpCmd::Next),
            On::SpPrev => self.sp_send(SpCmd::Previous),
            On::SpShuffle => self.sp_send(SpCmd::Shuffle(!pl.shuffle)),
            On::SpRepeat => self.sp_send(SpCmd::Repeat(sp::next_repeat(&pl.repeat).into())),
            _ => {}
        }
    }

    pub fn sp_devices_menu(&mut self, at: wex_core::Point) {
        let items: Vec<MenuEntry> = if self.online.sp_devices.is_empty() {
            vec![MenuEntry { label: tr("No devices: open Spotify somewhere").into(), cmd: None, checked: false }]
        } else {
            self.online
                .sp_devices
                .iter()
                .enumerate()
                .map(|(i, d)| MenuEntry { label: format!("{} · {}", d.name, d.kind), cmd: Some(Cmd::SpDevice(i)), checked: d.active })
                .collect()
        };
        self.open_menu(items, at);
    }

    /// Enter in the search field on an online page.
    pub fn online_submit(&mut self) {
        let q = self.search.edit.text().trim().to_string();
        match self.lib_view {
            LibView::YouTube => self.yt_search(&q),
            LibView::Spotify => self.sp_search(&q),
            LibView::Downloads if !q.is_empty() => self.add_download(&q, &q, false),
            _ => {}
        }
        self.search_focus = false;
    }

    /// Keys for a focused field on the Accounts page; true when taken.
    pub fn online_field_key(&mut self, vk: u16) -> bool {
        let Some(i) = self.online.field_focus else { return false };
        let hwnd = self.hwnd;
        match self.online.fields[i as usize].key(hwnd, windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk)) {
            TextInput::Submit | TextInput::Cancel => {
                self.online.field_focus = None;
                self.online.save();
            }
            _ => {}
        }
        self.invalidate();
        true
    }

    /// A field lost focus: keep what it says.
    pub fn online_fields_done(&mut self) {
        self.online.save();
    }

    pub fn online_field_char(&mut self, unit: u16) -> bool {
        let Some(i) = self.online.field_focus else { return false };
        self.online.fields[i as usize].char(unit);
        self.invalidate();
        true
    }

    /// Clicks on the online pages' controls.
    pub fn online_activate(&mut self, o: On) {
        let below = self.target_rect(Hit::On(o)).map(|r| wex_core::Point::new(r.x, r.bottom() + 4.0)).unwrap_or_default();
        match o {
            On::Tab(t) if self.lib_view == LibView::YouTube => self.yt_tab(t),
            On::Tab(t) => self.sp_tab(t),
            On::Field(i) => {
                self.online.field_focus = Some(i);
                self.search_focus = false;
            }
            On::SignIn(s) => self.sign_in(s),
            On::SignOut(s) => self.sign_out(s),
            On::InstallTool => self.install_tool(false),
            On::UpdateTool => self.install_tool(true),
            On::Item(i) => self.online_row(i),
            On::Download(i, audio) => self.download_row(i, audio),
            On::Job(i, b) => self.job_button(i, b),
            On::DownloadLink => {
                let q = self.search.edit.text().trim().to_string();
                if q.is_empty() {
                    self.snack(tr("Paste a YouTube link in the search field, then choose Download."));
                } else {
                    self.add_download(&q, &q, false);
                    self.search.edit.set_text("");
                }
            }
            On::ClearDone => self.clear_done(),
            On::SpDevices => self.sp_devices_menu(below),
            On::Quality => {
                let above = self.target_rect(Hit::On(o)).map(|r| wex_core::Point::new(r.x, r.y - 4.0)).unwrap_or_default();
                self.quality_menu(above);
            }
            On::SpVolume => {}
            On::Accounts => self.nav(LibView::Accounts),
            b => self.sp_button(b),
        }
        self.invalidate();
    }

    /// Dragging the Spotify volume slider (sent when let go).
    pub fn online_drag(&mut self, o: On, f: f32, done: bool) {
        if o == On::SpVolume {
            let v = (f * 100.0).round() as u32;
            if let Some(d) = self.online.sp_player.device.as_mut() {
                d.volume = Some(v);
            }
            if done {
                self.sp_send(SpCmd::Volume(v));
            }
        }
    }

    pub fn online_tick(&mut self, t: f64) -> (bool, u32) {
        let mut repaint = false;
        let mut wait = u32::MAX;
        if !self.online.running.is_empty() {
            repaint |= self.poll_jobs();
            wait = 500;
        }
        // Spotify's state, while its page shows (or it plays and the bar shows).
        let sp_visible = self.mode == Mode::Library && self.lib_view == LibView::Spotify;
        if sp_visible && self.online.acc.spotify.is_some() {
            if t - self.online.sp_polled > 3.0 {
                self.sp_poll();
            }
            // The progress bar moves between polls.
            if self.online.sp_player.playing {
                repaint = true;
                wait = wait.min(500);
            }
            wait = wait.min(1000);
        }
        (repaint, wait)
    }

    /// How tall an online page's content is.
    pub fn online_content_h(&self) -> f32 {
        match self.lib_view {
            LibView::YouTube | LibView::Spotify => {
                let rows = self.online.page(self.lib_view).map(|p| p.rows.len()).unwrap_or(0);
                let top = if self.lib_view == LibView::Spotify { SP_TOP } else { YT_TOP };
                top + rows as f32 * if self.lib_view == LibView::YouTube { ROW_YT } else { crate::app::ROW_H } + 24.0
            }
            LibView::Downloads => 56.0 + self.online.jobs.len() as f32 * 80.0 + 24.0,
            LibView::Accounts => 760.0,
            _ => 0.0,
        }
    }
}

/// The account's name, right after signing in.
fn account_name(svc: u8, tokens: &Tokens) -> Option<String> {
    if svc == 0 {
        let r = net::get(&yt::api_url("channels", "part=snippet&mine=true", None), Some(&tokens.access)).ok()?;
        let v: serde_json::Value = serde_json::from_str(&r.text()).ok()?;
        v.get("items")?.get(0)?.get("snippet")?.get("title")?.as_str().map(str::to_string)
    } else {
        let r = net::get(&format!("{}/me", sp::API), Some(&tokens.access)).ok()?;
        sp::profile_name(&r.text()).ok()
    }
}

/// Picks the streams for `height` (0: sound only), reads them, fetches subtitles.
fn resolve_streams(video: yt::Video, height: u32, subs_on: bool) -> Result<Resolved, String> {
    let subs = if subs_on { fetch_subs(&video) } else { Vec::new() };
    resolve_streams_at(video, height, subs)
}

fn resolve_streams_at(video: yt::Video, height: u32, subs: Vec<(String, Vec<Cue>)>) -> Result<Resolved, String> {
    let s = yt::pick(&video.formats, height, height == 0).ok_or(tr("yt-dlp found no stream Media can play."))?;
    let headers = s.video.as_ref().or(s.audio.as_ref()).map(|f| f.headers.clone()).unwrap_or_default();
    let src = match (&s.video, &s.audio) {
        (Some(v), a) => Source { url: v.url.clone(), audio: a.as_ref().map(|a| a.url.clone()), headers },
        (None, Some(a)) => Source { url: a.url.clone(), audio: None, headers },
        (None, None) => return Err(tr("No stream to play.").into()),
    };
    let info = ff::probe_source(&src)?;
    let got = s.video.as_ref().map(|v| v.height).unwrap_or(0);
    Ok(Resolved { video, src, info, subs, height: got })
}

/// The video's subtitles: its own tracks (a few), else YouTube's English captions.
fn fetch_subs(video: &yt::Video) -> Vec<(String, Vec<Cue>)> {
    let mut picks: Vec<&yt::SubTrack> = video.subs.iter().filter(|s| !s.auto).take(4).collect();
    if picks.is_empty() {
        picks.extend(video.subs.iter().filter(|s| s.auto && (s.lang == "en" || s.lang.starts_with("en-"))).take(1));
    }
    picks
        .into_iter()
        .filter_map(|t| {
            let text = if t.url.starts_with("http") {
                net::get(&t.url, None).ok().filter(|r| r.ok())?.text()
            } else {
                std::fs::read_to_string(&t.url).ok()?
            };
            let cues = subs::parse(&text);
            let label = if t.name.is_empty() { ff::language_name(&t.lang) } else { t.name.clone() };
            let label = if t.auto { tr_fmt("{label} (automatic)", &[("label", &label)]) } else { label };
            (!cues.is_empty()).then_some((label, cues))
        })
        .collect()
}
