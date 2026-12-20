//! Spotify, as a Connect remote: the Web API's answers (the account's
//! playlists, saved songs, search, the player and its devices) and the
//! requests that steer playback. The sound plays on the Spotify app or a
//! Connect device; wexplorer Media shows and controls it.

use serde_json::Value;

pub const API: &str = "https://api.spotify.com/v1";

/// A song (or podcast episode).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    pub uri: String,
    pub id: String,
    pub name: String,
    pub artists: String,
    pub album: String,
    pub art: String,
    pub ms: u64,
    pub explicit: bool,
}

/// A playlist, album or artist in a list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub uri: String,
    pub id: String,
    pub name: String,
    /// Owner (playlist), artists (album), genres (artist).
    pub sub: String,
    pub art: String,
    pub count: u64,
}

/// A Connect device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// "Computer", "Smartphone", "Speaker"...
    pub kind: String,
    pub active: bool,
    pub restricted: bool,
    /// 0..=100, None when the device's volume cannot be set.
    pub volume: Option<u32>,
}

/// What is playing, and where.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Player {
    pub device: Option<Device>,
    pub playing: bool,
    pub shuffle: bool,
    /// "off", "context", "track"
    pub repeat: String,
    pub progress_ms: u64,
    pub track: Option<Track>,
    /// The playlist or album playing, if any.
    pub context: String,
}

/// A page of results, and the URL of the next one.
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
    pub total: u64,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn u(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_u64()).unwrap_or(0)
}

/// The image closest to 300 px wide (Spotify lists them largest first).
fn art(images: Option<&Value>) -> String {
    let list: Vec<&Value> = images.and_then(|i| i.as_array()).into_iter().flatten().collect();
    list.iter().min_by_key(|i| (u(i, "width") as i64 - 300).abs()).map(|i| s(i, "url")).unwrap_or_default()
}

fn names(list: Option<&Value>) -> String {
    list.and_then(|a| a.as_array()).into_iter().flatten().map(|a| s(a, "name")).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ")
}

fn track(t: &Value) -> Option<Track> {
    let uri = s(t, "uri");
    if uri.is_empty() {
        return None;
    }
    // Songs have an album; podcast episodes a show and their own images.
    let (album, art_src) = match t.get("album") {
        Some(a) => (s(a, "name"), a.get("images")),
        None => (t.get("show").map(|sh| s(sh, "name")).unwrap_or_default(), t.get("images")),
    };
    let artists = match t.get("artists") {
        Some(a) => names(Some(a)),
        None => t.get("show").map(|sh| s(sh, "publisher")).unwrap_or_default(),
    };
    Some(Track {
        uri,
        id: s(t, "id"),
        name: s(t, "name"),
        artists,
        album,
        art: art(art_src),
        ms: u(t, "duration_ms"),
        explicit: t.get("explicit").and_then(|e| e.as_bool()).unwrap_or(false),
    })
}

fn parse(json: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(e) = v.get("error") {
        let msg = e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()).unwrap_or("Spotify refused the request");
        return Err(msg.to_string());
    }
    Ok(v)
}

fn page<T>(v: &Value, f: impl Fn(&Value) -> Option<T>) -> Page<T> {
    Page {
        items: v.get("items").and_then(|i| i.as_array()).into_iter().flatten().filter_map(f).collect(),
        next: v.get("next").and_then(|n| n.as_str()).map(str::to_string),
        total: u(v, "total"),
    }
}

/// `me/playlists`
pub fn playlists(json: &str) -> Result<Page<Item>, String> {
    let v = parse(json)?;
    Ok(page(&v, |p| {
        Some(Item {
            uri: s(p, "uri"),
            id: s(p, "id"),
            name: s(p, "name"),
            sub: p.get("owner").map(|o| s(o, "display_name")).unwrap_or_default(),
            art: art(p.get("images")),
            count: p.get("tracks").map(|t| u(t, "total")).unwrap_or(0),
        })
    }))
}

/// `me/tracks` and `playlists/{id}/tracks`: items wrap the track; local
/// files and removed songs come without a URI and are left out.
pub fn saved_tracks(json: &str) -> Result<Page<Track>, String> {
    let v = parse(json)?;
    Ok(page(&v, |i| i.get("track").and_then(track)))
}

/// `me/albums`
pub fn saved_albums(json: &str) -> Result<Page<Item>, String> {
    let v = parse(json)?;
    Ok(page(&v, |i| i.get("album").map(album)))
}

fn album(a: &Value) -> Item {
    Item {
        uri: s(a, "uri"),
        id: s(a, "id"),
        name: s(a, "name"),
        sub: names(a.get("artists")),
        art: art(a.get("images")),
        count: u(a, "total_tracks"),
    }
}

fn artist(a: &Value) -> Item {
    let genres: Vec<String> =
        a.get("genres").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|g| g.as_str().map(str::to_string)).take(2).collect();
    Item { uri: s(a, "uri"), id: s(a, "id"), name: s(a, "name"), sub: genres.join(", "), art: art(a.get("images")), count: 0 }
}

/// `albums/{id}/tracks`: the album's tracks carry no album, so it is given.
pub fn album_tracks(json: &str, album: &Item) -> Result<Page<Track>, String> {
    let v = parse(json)?;
    Ok(page(&v, |t| {
        track(t).map(|mut t| {
            t.album = album.name.clone();
            t.art = album.art.clone();
            t
        })
    }))
}

/// What `search?type=track,album,artist,playlist` found.
#[derive(Default)]
pub struct Found {
    pub tracks: Vec<Track>,
    pub albums: Vec<Item>,
    pub artists: Vec<Item>,
    pub playlists: Vec<Item>,
}

pub fn search(json: &str) -> Result<Found, String> {
    let v = parse(json)?;
    let list = |k: &str| -> Vec<Value> {
        v.get(k)
            .and_then(|x| x.get("items"))
            .and_then(|i| i.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|x| !x.is_null())
            .collect()
    };
    Ok(Found {
        tracks: list("tracks").iter().filter_map(track).collect(),
        albums: list("albums").iter().map(album).collect(),
        artists: list("artists").iter().map(artist).collect(),
        playlists: list("playlists")
            .iter()
            .map(|p| Item {
                uri: s(p, "uri"),
                id: s(p, "id"),
                name: s(p, "name"),
                sub: p.get("owner").map(|o| s(o, "display_name")).unwrap_or_default(),
                art: art(p.get("images")),
                count: p.get("tracks").map(|t| u(t, "total")).unwrap_or(0),
            })
            .collect(),
    })
}

pub fn search_url(query: &str) -> String {
    format!("{API}/search?type=track,album,artist,playlist&limit=20&q={}", super::oauth::encode(query))
}

fn device(d: &Value) -> Device {
    Device {
        id: s(d, "id"),
        name: s(d, "name"),
        kind: s(d, "type"),
        active: d.get("is_active").and_then(|x| x.as_bool()).unwrap_or(false),
        restricted: d.get("is_restricted").and_then(|x| x.as_bool()).unwrap_or(false),
        volume: if d.get("supports_volume").and_then(|x| x.as_bool()) == Some(false) {
            None
        } else {
            d.get("volume_percent").and_then(|x| x.as_u64()).map(|v| v as u32)
        },
    }
}

/// `me/player/devices`
pub fn devices(json: &str) -> Result<Vec<Device>, String> {
    let v = parse(json)?;
    Ok(v.get("devices").and_then(|d| d.as_array()).into_iter().flatten().map(device).collect())
}

/// `me/player?additional_types=episode`; an empty answer (HTTP 204) means
/// nothing is playing anywhere.
pub fn player(json: &str) -> Result<Player, String> {
    if json.trim().is_empty() {
        return Ok(Player::default());
    }
    let v = parse(json)?;
    Ok(Player {
        device: v.get("device").filter(|d| !d.is_null()).map(device),
        playing: v.get("is_playing").and_then(|x| x.as_bool()).unwrap_or(false),
        shuffle: v.get("shuffle_state").and_then(|x| x.as_bool()).unwrap_or(false),
        repeat: {
            let r = s(&v, "repeat_state");
            if r.is_empty() {
                "off".into()
            } else {
                r
            }
        },
        progress_ms: u(&v, "progress_ms"),
        track: v.get("item").filter(|i| !i.is_null()).and_then(track),
        context: v.get("context").filter(|c| !c.is_null()).map(|c| s(c, "uri")).unwrap_or_default(),
    })
}

/// `me`: the account's display name.
pub fn profile_name(json: &str) -> Result<String, String> {
    let v = parse(json)?;
    let n = s(&v, "display_name");
    Ok(if n.is_empty() { s(&v, "id") } else { n })
}

/// A request that steers playback.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Play a playlist or album from one of its songs (`offset` is a track URI).
    PlayContext {
        context: String,
        offset: Option<String>,
    },
    /// Play these songs, from the first.
    PlayTracks(Vec<String>),
    Resume,
    Pause,
    Next,
    Previous,
    Seek(u64),
    Volume(u32),
    Shuffle(bool),
    /// "off", "context" or "track".
    Repeat(String),
    /// Move playback to a device (and keep playing).
    Transfer(String),
    /// Add a song to the queue.
    Queue(String),
}

/// An HTTP request: method, URL and JSON body ("" for none).
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub body: String,
}

fn quote(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

impl Command {
    /// The request, sent to `device` when one is chosen.
    pub fn request(&self, device: Option<&str>) -> Request {
        let dev = |sep: char| device.map(|d| format!("{sep}device_id={}", super::oauth::encode(d))).unwrap_or_default();
        let r = |method, path: String, body: String| Request { method, url: format!("{API}/me/player{path}"), body };
        match self {
            Command::PlayContext { context, offset } => {
                let off = offset.as_ref().map(|o| format!(",\"offset\":{{\"uri\":{}}}", quote(o))).unwrap_or_default();
                r("PUT", format!("/play{}", dev('?')), format!("{{\"context_uri\":{}{off}}}", quote(context)))
            }
            Command::PlayTracks(uris) => {
                let list: Vec<String> = uris.iter().map(|u| quote(u)).collect();
                r("PUT", format!("/play{}", dev('?')), format!("{{\"uris\":[{}]}}", list.join(",")))
            }
            Command::Resume => r("PUT", format!("/play{}", dev('?')), String::new()),
            Command::Pause => r("PUT", format!("/pause{}", dev('?')), String::new()),
            Command::Next => r("POST", format!("/next{}", dev('?')), String::new()),
            Command::Previous => r("POST", format!("/previous{}", dev('?')), String::new()),
            Command::Seek(ms) => r("PUT", format!("/seek?position_ms={ms}{}", dev('&')), String::new()),
            Command::Volume(v) => r("PUT", format!("/volume?volume_percent={}{}", v.min(&100), dev('&')), String::new()),
            Command::Shuffle(on) => r("PUT", format!("/shuffle?state={on}{}", dev('&')), String::new()),
            Command::Repeat(m) => r("PUT", format!("/repeat?state={m}{}", dev('&')), String::new()),
            Command::Transfer(id) => r("PUT", String::new(), format!("{{\"device_ids\":[{}],\"play\":true}}", quote(id))),
            Command::Queue(uri) => r("POST", format!("/queue?uri={}{}", super::oauth::encode(uri), dev('&')), String::new()),
        }
    }
}

/// The next repeat mode: off → context → track → off.
pub fn next_repeat(mode: &str) -> &'static str {
    match mode {
        "off" => "context",
        "context" => "track",
        _ => "off",
    }
}

/// "3:07", "1:02:03".
pub fn fmt_ms(ms: u64) -> String {
    let t = ms / 1000;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: &str = r#"{"uri": "spotify:track:T1", "id": "T1", "name": "Song", "duration_ms": 187000, "explicit": true,
        "artists": [{"name": "A"}, {"name": "B"}],
        "album": {"name": "Alb", "images": [{"url": "640", "width": 640}, {"url": "300", "width": 300}, {"url": "64", "width": 64}]}}"#;

    #[test]
    fn parses_lists() {
        let saved = format!(
            r#"{{"items": [{{"track": {TRACK}}}, {{"track": {{"uri": "", "name": "local"}}}}, {{"track": null}}], "next": "N", "total": 41}}"#
        );
        let p = saved_tracks(&saved).unwrap();
        assert_eq!(p.items.len(), 1);
        let t = &p.items[0];
        assert_eq!((t.name.as_str(), t.artists.as_str(), t.album.as_str(), t.art.as_str()), ("Song", "A, B", "Alb", "300"));
        assert!(t.explicit && t.ms == 187000);
        assert_eq!((p.next.as_deref(), p.total), (Some("N"), 41));
        let pl = r#"{"items": [{"uri": "spotify:playlist:P", "id": "P", "name": "Mix", "owner": {"display_name": "me"},
                     "tracks": {"total": 7}, "images": []}], "next": null}"#;
        let p = playlists(pl).unwrap();
        assert_eq!((p.items[0].sub.as_str(), p.items[0].count), ("me", 7));
        assert!(p.next.is_none());
        let al = r#"{"items": [{"album": {"uri": "spotify:album:X", "id": "X", "name": "Rec", "artists": [{"name": "Z"}], "total_tracks": 9}}]}"#;
        let a = saved_albums(al).unwrap().items.remove(0);
        assert_eq!((a.sub.as_str(), a.count), ("Z", 9));
        let at = r#"{"items": [{"uri": "spotify:track:Q", "name": "In", "duration_ms": 1000, "artists": [{"name": "Z"}]}]}"#;
        assert_eq!(album_tracks(at, &a).unwrap().items[0].album, "Rec");
        assert_eq!(
            playlists(r#"{"error": {"status": 401, "message": "The access token expired"}}"#).err().unwrap(),
            "The access token expired"
        );
    }

    #[test]
    fn parses_search() {
        let j = format!(
            r#"{{"tracks": {{"items": [{TRACK}]}}, "albums": {{"items": [{{"uri": "spotify:album:X", "name": "Rec", "artists": []}}]}},
               "artists": {{"items": [{{"uri": "spotify:artist:R", "name": "Art", "genres": ["pop", "rock", "jazz"]}}]}},
               "playlists": {{"items": [null, {{"uri": "spotify:playlist:P", "name": "Mix", "owner": {{"display_name": "o"}}}}]}}}}"#
        );
        let f = search(&j).unwrap();
        assert_eq!((f.tracks.len(), f.albums.len(), f.artists.len(), f.playlists.len()), (1, 1, 1, 1));
        assert_eq!(f.artists[0].sub, "pop, rock");
        assert!(search_url("a b&c").ends_with("&q=a%20b%26c"));
    }

    #[test]
    fn parses_player() {
        assert_eq!(player("").unwrap(), Player::default());
        let j = format!(
            r#"{{"device": {{"id": "D1", "name": "Desk", "type": "Computer", "is_active": true, "volume_percent": 40, "supports_volume": true}},
               "is_playing": true, "shuffle_state": true, "repeat_state": "context", "progress_ms": 61000,
               "context": {{"uri": "spotify:playlist:P"}}, "item": {TRACK}}}"#
        );
        let p = player(&j).unwrap();
        assert!(p.playing && p.shuffle);
        assert_eq!((p.repeat.as_str(), p.progress_ms, p.context.as_str()), ("context", 61000, "spotify:playlist:P"));
        let d = p.device.unwrap();
        assert_eq!((d.name.as_str(), d.volume), ("Desk", Some(40)));
        assert_eq!(p.track.unwrap().id, "T1");
        let ep = r#"{"is_playing": false, "item": {"uri": "spotify:episode:E", "name": "Ep", "duration_ms": 3723000,
                    "show": {"name": "Show", "publisher": "Pub"}, "images": [{"url": "i", "width": 300}]}, "device": null}"#;
        let p = player(ep).unwrap();
        let t = p.track.unwrap();
        assert_eq!((t.album.as_str(), t.artists.as_str(), t.art.as_str()), ("Show", "Pub", "i"));
        assert!(p.device.is_none());
        assert_eq!(fmt_ms(t.ms), "1:02:03");
        let devs = r#"{"devices": [{"id": "D2", "name": "Phone", "type": "Smartphone", "is_active": false, "volume_percent": 80, "supports_volume": false}]}"#;
        assert_eq!(devices(devs).unwrap()[0].volume, None);
        assert_eq!(profile_name(r#"{"id": "u1", "display_name": null}"#).unwrap(), "u1");
    }

    #[test]
    fn commands() {
        let c = Command::PlayContext { context: "spotify:playlist:P".into(), offset: Some("spotify:track:T".into()) };
        assert_eq!(
            c.request(Some("D 1")),
            Request {
                method: "PUT",
                url: format!("{API}/me/player/play?device_id=D%201"),
                body: r#"{"context_uri":"spotify:playlist:P","offset":{"uri":"spotify:track:T"}}"#.into()
            }
        );
        assert_eq!(Command::PlayTracks(vec!["a".into(), "b".into()]).request(None).body, r#"{"uris":["a","b"]}"#);
        assert_eq!(Command::Seek(5000).request(Some("D")).url, format!("{API}/me/player/seek?position_ms=5000&device_id=D"));
        assert_eq!(Command::Volume(150).request(None).url, format!("{API}/me/player/volume?volume_percent=100"));
        assert_eq!(Command::Next.request(None).method, "POST");
        let t = Command::Transfer("D9".into()).request(None);
        assert_eq!((t.url.as_str(), t.body.as_str()), (&*format!("{API}/me/player"), r#"{"device_ids":["D9"],"play":true}"#));
        assert_eq!(Command::Queue("spotify:track:T".into()).request(None).url, format!("{API}/me/player/queue?uri=spotify%3Atrack%3AT"));
        assert_eq!(next_repeat("off"), "context");
        assert_eq!(next_repeat("track"), "off");
    }
}
