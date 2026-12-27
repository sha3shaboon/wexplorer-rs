//! The music library: songs read from the Music folder, grouped into
//! albums, artists and genres, searched, with recently played songs and
//! saved playlists. Kept as JSON between runs; a rescan only reads the
//! files that are new or changed.

use crate::i18n::{tr, tx};
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// One song.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: u32,
    pub track: u32,
    pub disc: u32,
    /// Seconds.
    pub duration: f64,
    pub size: u64,
    /// Last write time (any monotonic unit; only compared for equality).
    pub mtime: u64,
    /// When the song entered the library (seconds since the epoch).
    pub added: u64,
}

pub const UNKNOWN_ARTIST: &str = tx("Unknown artist");
pub const UNKNOWN_ALBUM: &str = tx("Unknown album");
pub const UNKNOWN_GENRE: &str = tx("Unknown genre");

impl Track {
    /// A track from a file's tags (FFmpeg's metadata keys, any case), its
    /// duration, size and write time. Missing titles come from the file
    /// name.
    pub fn from_tags(path: &str, tags: &[(String, String)], duration: f64, size: u64, mtime: u64) -> Track {
        let get = |keys: &[&str]| -> String {
            keys.iter()
                .find_map(|k| tags.iter().find(|(t, v)| t.eq_ignore_ascii_case(k) && !v.trim().is_empty()))
                .map(|(_, v)| v.trim().to_string())
                .unwrap_or_default()
        };
        let mut title = get(&["title"]);
        if title.is_empty() {
            let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
            title = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).to_string();
        }
        Track {
            path: path.to_string(),
            title,
            artist: get(&["artist", "performer", "author"]),
            album: get(&["album"]),
            album_artist: get(&["album_artist", "albumartist", "album artist"]),
            genre: get(&["genre"]),
            year: leading_number(&get(&["date", "year", "originaldate"])),
            track: leading_number(&get(&["track", "tracknumber"])),
            disc: leading_number(&get(&["disc", "discnumber"])),
            duration: if duration.is_finite() && duration > 0.0 { duration } else { 0.0 },
            size,
            mtime,
            added: 0,
        }
    }

    pub fn artist_or_unknown(&self) -> &str {
        if self.artist.is_empty() {
            tr(UNKNOWN_ARTIST)
        } else {
            &self.artist
        }
    }

    /// The artist an album is filed under: the album artist, else the artist.
    pub fn album_artist_or_artist(&self) -> &str {
        if !self.album_artist.is_empty() {
            &self.album_artist
        } else {
            self.artist_or_unknown()
        }
    }

    pub fn album_or_unknown(&self) -> &str {
        if self.album.is_empty() {
            tr(UNKNOWN_ALBUM)
        } else {
            &self.album
        }
    }

    pub fn genre_or_unknown(&self) -> &str {
        if self.genre.is_empty() {
            tr(UNKNOWN_GENRE)
        } else {
            &self.genre
        }
    }
}

/// "3/12" → 3, "2019-05-01" → 2019, "x" → 0.
fn leading_number(s: &str) -> u32 {
    let d: String = s.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    d.parse().unwrap_or(0)
}

/// How names sort: case-insensitive, a leading "The " ignored.
pub fn sort_key(s: &str) -> String {
    let l = s.trim().to_lowercase();
    l.strip_prefix("the ").map(str::to_string).unwrap_or(l)
}

/// An album: its songs in disc and track order.
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub year: u32,
    /// Indices into `Library::tracks`.
    pub tracks: Vec<usize>,
}

/// An artist, genre or other named group of songs.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub tracks: Vec<usize>,
    /// How many albums the songs are on.
    pub albums: usize,
}

/// A saved playlist.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub paths: Vec<String>,
}

/// How the song list sorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SongSort {
    #[default]
    Title,
    Artist,
    Album,
    Added,
}

/// What a rescan has to do.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScanPlan {
    /// Files to read tags from (new, or changed since they were read).
    pub read: Vec<String>,
    /// Songs whose files are gone.
    pub gone: Vec<String>,
}

/// Recently played songs kept.
pub const RECENT: usize = 50;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub tracks: Vec<Track>,
    /// Most recent first.
    pub recent: Vec<String>,
    pub playlists: Vec<Playlist>,
}

impl Library {
    pub fn from_json(s: &str) -> Library {
        serde_json::from_str(s).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Compares what is in the library with the files found on disk
    /// (path, size, write time).
    pub fn plan(&self, found: &[(String, u64, u64)]) -> ScanPlan {
        let known: HashMap<&str, &Track> = self.tracks.iter().map(|t| (t.path.as_str(), t)).collect();
        let mut seen = HashSet::new();
        let mut plan = ScanPlan::default();
        for (p, size, mtime) in found {
            seen.insert(p.to_lowercase());
            match known.get(p.as_str()) {
                Some(t) if t.size == *size && t.mtime == *mtime => {}
                _ => plan.read.push(p.clone()),
            }
        }
        plan.gone = self.tracks.iter().filter(|t| !seen.contains(&t.path.to_lowercase())).map(|t| t.path.clone()).collect();
        plan
    }

    /// Applies a scan: drops the songs that are gone and adds or replaces
    /// the ones read (keeping when a replaced song was first added).
    pub fn apply(&mut self, gone: &[String], read: Vec<Track>, now: u64) {
        let gone: HashSet<&str> = gone.iter().map(String::as_str).collect();
        self.tracks.retain(|t| !gone.contains(t.path.as_str()));
        let at: HashMap<String, usize> = self.tracks.iter().enumerate().map(|(i, t)| (t.path.clone(), i)).collect();
        for mut t in read {
            match at.get(&t.path) {
                Some(&i) => {
                    t.added = self.tracks[i].added;
                    self.tracks[i] = t;
                }
                None => {
                    t.added = now;
                    self.tracks.push(t);
                }
            }
        }
    }

    /// Every song, sorted.
    pub fn songs(&self, by: SongSort) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.tracks.len()).collect();
        let t = &self.tracks;
        match by {
            SongSort::Title => v.sort_by_cached_key(|&i| sort_key(&t[i].title)),
            SongSort::Artist => {
                v.sort_by_cached_key(|&i| (sort_key(t[i].artist_or_unknown()), sort_key(&t[i].album), t[i].disc, t[i].track))
            }
            SongSort::Album => v.sort_by_cached_key(|&i| (sort_key(t[i].album_or_unknown()), t[i].disc, t[i].track)),
            SongSort::Added => v.sort_by_key(|&i| std::cmp::Reverse(t[i].added)),
        }
        v
    }

    /// Albums, sorted by title; the same title by different artists is two
    /// albums.
    pub fn albums(&self) -> Vec<Album> {
        let mut map: BTreeMap<(String, String), Album> = BTreeMap::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let artist = t.album_artist_or_artist().to_string();
            let title = t.album_or_unknown().to_string();
            let a =
                map.entry((sort_key(&title), sort_key(&artist))).or_insert_with(|| Album { title, artist, year: 0, tracks: Vec::new() });
            a.year = a.year.max(t.year);
            a.tracks.push(i);
        }
        let mut v: Vec<Album> = map.into_values().collect();
        for a in &mut v {
            a.tracks.sort_by_key(|&i| (self.tracks[i].disc, self.tracks[i].track, sort_key(&self.tracks[i].title)));
        }
        v
    }

    /// Artists (by album artist, else artist), sorted.
    pub fn artists(&self) -> Vec<Group> {
        self.group(|t| t.album_artist_or_artist().to_string())
    }

    pub fn genres(&self) -> Vec<Group> {
        self.group(|t| t.genre_or_unknown().to_string())
    }

    fn group(&self, key: impl Fn(&Track) -> String) -> Vec<Group> {
        let mut map: BTreeMap<String, (String, Vec<usize>)> = BTreeMap::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let name = key(t);
            map.entry(sort_key(&name)).or_insert_with(|| (name, Vec::new())).1.push(i);
        }
        map.into_values()
            .map(|(name, mut tracks)| {
                tracks.sort_by_cached_key(|&i| (sort_key(&self.tracks[i].album), self.tracks[i].disc, self.tracks[i].track));
                let albums = tracks.iter().map(|&i| sort_key(&self.tracks[i].album)).collect::<HashSet<_>>().len();
                Group { name, tracks, albums }
            })
            .collect()
    }

    /// Songs matching every word of `query` in their title, artist, album
    /// or genre; title matches first.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(u8, String, usize)> = Vec::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let title = t.title.to_lowercase();
            let hay = format!(
                "{title}\n{}\n{}\n{}\n{}",
                t.artist.to_lowercase(),
                t.album_artist.to_lowercase(),
                t.album.to_lowercase(),
                t.genre.to_lowercase()
            );
            if words.iter().all(|w| hay.contains(w.as_str())) {
                let rank = if title.starts_with(words[0].as_str()) {
                    0
                } else if words.iter().all(|w| title.contains(w.as_str())) {
                    1
                } else {
                    2
                };
                hits.push((rank, sort_key(&t.title), i));
            }
        }
        hits.sort();
        hits.into_iter().map(|(_, _, i)| i).collect()
    }

    pub fn index_of(&self, path: &str) -> Option<usize> {
        self.tracks.iter().position(|t| t.path.eq_ignore_ascii_case(path))
    }

    /// Notes that `path` was played: it moves to the front of Recent.
    pub fn played(&mut self, path: &str) {
        self.recent.retain(|p| !p.eq_ignore_ascii_case(path));
        self.recent.insert(0, path.to_string());
        self.recent.truncate(RECENT);
    }

    /// Creates a playlist named `name` (made unique: "Mix (2)").
    pub fn new_playlist(&mut self, name: &str, paths: Vec<String>) -> usize {
        let base = if name.trim().is_empty() { "Playlist" } else { name.trim() };
        let mut n = base.to_string();
        let mut k = 2;
        while self.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&n)) {
            n = format!("{base} ({k})");
            k += 1;
        }
        self.playlists.push(Playlist { name: n, paths });
        self.playlists.len() - 1
    }

    /// Adds songs to playlist `at`, skipping those already in it.
    pub fn add_to_playlist(&mut self, at: usize, paths: &[String]) {
        if let Some(p) = self.playlists.get_mut(at) {
            for x in paths {
                if !p.paths.iter().any(|y| y.eq_ignore_ascii_case(x)) {
                    p.paths.push(x.clone());
                }
            }
        }
    }

    /// The library's songs of a playlist, in its order (missing files skipped).
    pub fn playlist_tracks(&self, at: usize) -> Vec<usize> {
        self.playlists.get(at).map(|p| p.paths.iter().filter_map(|x| self.index_of(x)).collect()).unwrap_or_default()
    }

    /// Total length of some songs, in seconds.
    pub fn total(&self, tracks: &[usize]) -> f64 {
        tracks.iter().filter_map(|&i| self.tracks.get(i)).map(|t| t.duration).sum()
    }
}

/// The picture files a folder may hold for its album, best first.
pub fn cover_file(names: &[String]) -> Option<&str> {
    const BEST: &[&str] = &["cover", "folder", "front", "album", "albumart"];
    let pics: Vec<&String> = names
        .iter()
        .filter(|n| {
            let l = n.to_lowercase();
            l.ends_with(".jpg") || l.ends_with(".jpeg") || l.ends_with(".png")
        })
        .collect();
    for b in BEST {
        if let Some(n) = pics.iter().find(|n| {
            let l = n.to_lowercase();
            l.rsplit_once('.').map(|(s, _)| s == *b).unwrap_or(false)
        }) {
            return Some(n);
        }
    }
    pics.iter().find(|n| n.to_lowercase().starts_with("albumart")).map(|s| s.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn lib() -> Library {
        let mut l = Library::default();
        let t = |p: &str, title: &str, artist: &str, album: &str, track: &str, genre: &str| {
            Track::from_tags(
                p,
                &tags(&[
                    ("TITLE", title),
                    ("artist", artist),
                    ("album", album),
                    ("track", track),
                    ("genre", genre),
                    ("date", "2019-03-01"),
                ]),
                200.0,
                1,
                1,
            )
        };
        l.apply(
            &[],
            vec![
                t(r"C:\M\b.mp3", "Bravo", "The Band", "Second", "2/10", "Rock"),
                t(r"C:\M\a.mp3", "Alpha", "The Band", "Second", "1/10", "Rock"),
                t(r"C:\M\c.flac", "Charlie", "Solo", "First", "1", "Jazz"),
                t(r"C:\M\d.ogg", "", "", "", "", ""),
            ],
            100,
        );
        l
    }

    #[test]
    fn tags_to_track() {
        let t = Track::from_tags(
            r"C:\Music\x\03 - Song.mp3",
            &tags(&[("Artist", " A "), ("track", "3/12"), ("disc", "1/2"), ("DATE", "1999")]),
            61.5,
            10,
            20,
        );
        assert_eq!(t.title, "03 - Song");
        assert_eq!(t.artist, "A");
        assert_eq!((t.track, t.disc, t.year), (3, 1, 1999));
        assert_eq!(t.album_or_unknown(), UNKNOWN_ALBUM);
        assert_eq!(t.album_artist_or_artist(), "A");
    }

    #[test]
    fn groups_and_sorts() {
        let l = lib();
        let albums = l.albums();
        assert_eq!(albums.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), vec!["First", "Second", UNKNOWN_ALBUM]);
        let second = &albums[1];
        assert_eq!(second.tracks.iter().map(|&i| l.tracks[i].title.as_str()).collect::<Vec<_>>(), vec!["Alpha", "Bravo"]);
        assert_eq!(second.year, 2019);
        let artists = l.artists();
        // "The Band" sorts under B.
        assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["The Band", "Solo", UNKNOWN_ARTIST]);
        assert_eq!(artists[0].albums, 1);
        assert_eq!(l.genres().len(), 3);
        let by_title: Vec<&str> = l.songs(SongSort::Title).iter().map(|&i| l.tracks[i].title.as_str()).collect();
        assert_eq!(by_title, vec!["Alpha", "Bravo", "Charlie", "d"]);
    }

    #[test]
    fn searches() {
        let l = lib();
        let r: Vec<&str> = l.search("band").iter().map(|&i| l.tracks[i].title.as_str()).collect();
        assert_eq!(r, vec!["Alpha", "Bravo"]);
        let r: Vec<&str> = l.search("BR rock").iter().map(|&i| l.tracks[i].title.as_str()).collect();
        assert_eq!(r, vec!["Bravo"]);
        assert!(l.search("   ").is_empty());
        assert!(l.search("zzz").is_empty());
    }

    #[test]
    fn rescans_only_changes() {
        let l = lib();
        let found = vec![(r"C:\M\a.mp3".to_string(), 1, 1), (r"C:\M\b.mp3".to_string(), 2, 1), (r"C:\M\e.mp3".to_string(), 1, 1)];
        let p = l.plan(&found);
        assert_eq!(p.read, vec![r"C:\M\b.mp3".to_string(), r"C:\M\e.mp3".to_string()]);
        assert_eq!(p.gone, vec![r"C:\M\c.flac".to_string(), r"C:\M\d.ogg".to_string()]);
        let mut l2 = l.clone();
        l2.apply(&p.gone, vec![Track::from_tags(r"C:\M\b.mp3", &[], 1.0, 2, 1)], 500);
        assert_eq!(l2.tracks.len(), 2);
        let b = &l2.tracks[l2.index_of(r"c:\m\B.mp3").unwrap()];
        assert_eq!(b.added, 100);
        assert_eq!(b.size, 2);
    }

    #[test]
    fn recent_and_playlists() {
        let mut l = lib();
        l.played("x");
        l.played("y");
        l.played("X");
        assert_eq!(l.recent, vec!["X", "y"]);
        for i in 0..60 {
            l.played(&i.to_string());
        }
        assert_eq!(l.recent.len(), RECENT);
        let a = l.new_playlist("Mix", vec![r"C:\M\c.flac".into()]);
        let b = l.new_playlist("mix", vec![]);
        assert_eq!(l.playlists[b].name, "mix (2)");
        l.add_to_playlist(a, &[r"C:\M\c.flac".into(), r"C:\M\a.mp3".into(), "gone".into()]);
        assert_eq!(l.playlists[a].paths.len(), 3);
        assert_eq!(l.playlist_tracks(a).len(), 2);
        assert_eq!(l.total(&l.playlist_tracks(a)), 400.0);
        let back = Library::from_json(&l.to_json());
        assert_eq!(back, l);
        assert_eq!(Library::from_json("garbage"), Library::default());
    }

    #[test]
    fn covers() {
        let n: Vec<String> = ["01.mp3", "AlbumArt_{x}_Large.jpg", "Folder.JPG", "back.png"].map(String::from).into();
        assert_eq!(cover_file(&n), Some("Folder.JPG"));
        let n: Vec<String> = ["AlbumArtSmall.jpg"].map(String::from).into();
        assert_eq!(cover_file(&n), Some("AlbumArtSmall.jpg"));
        assert_eq!(cover_file(&["a.mp3".to_string()]), None);
    }
}
