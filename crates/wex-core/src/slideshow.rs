//! A changing wallpaper, which Explorer drove: a slideshow of a folder,
//! or Windows Spotlight's pictures. Which applies, in what order, and
//! the few file formats read to find out.

/// Where the wallpaper comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// One picture (or none): nothing changes it.
    Picture,
    /// The pictures in `folder`, one every `minutes`.
    Slideshow { folder: String, minutes: u32, shuffle: bool },
    /// Windows Spotlight's pictures already on this PC.
    Spotlight,
}

/// How long a Spotlight picture stays (Windows changes it about daily).
pub const SPOTLIGHT_MINUTES: u32 = 6 * 60;

/// `desktop.wallpaper = "spotlight"`.
pub const SPOTLIGHT: &str = "spotlight";

/// What Windows' own Personalization > Background is set to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowsBackground {
    /// `Wallpapers\BackgroundType`: 0 picture, 1 solid colour, 2 slideshow, 3 Spotlight.
    pub kind: Option<u32>,
    /// The slideshow's folder (from slideshow.ini).
    pub folder: Option<String>,
    /// `Desktop Slideshow\Interval`, in milliseconds.
    pub interval_ms: Option<u32>,
    pub shuffle: Option<bool>,
}

/// The source for `[desktop]`'s `wallpaper` and `slideshow` settings: a
/// slideshow folder of our own wins; "spotlight" is Spotlight; an empty
/// wallpaper follows what Windows is set to.
pub fn source(wallpaper: &str, folder: &str, minutes: u32, shuffle: bool, windows: &WindowsBackground) -> Source {
    if !folder.trim().is_empty() {
        return Source::Slideshow { folder: folder.trim().to_string(), minutes: minutes.max(1), shuffle };
    }
    if wallpaper.eq_ignore_ascii_case(SPOTLIGHT) {
        return Source::Spotlight;
    }
    if !wallpaper.is_empty() {
        return Source::Picture;
    }
    match windows.kind {
        Some(2) => match &windows.folder {
            Some(f) if !f.is_empty() => Source::Slideshow {
                folder: f.clone(),
                minutes: windows.interval_ms.map(|ms| (ms / 60_000).max(1)).unwrap_or(30),
                shuffle: windows.shuffle.unwrap_or(false),
            },
            _ => Source::Picture,
        },
        Some(3) => Source::Spotlight,
        _ => Source::Picture,
    }
}

/// Whether a file name is a picture the desktop can show.
pub fn is_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some((_, ext)) = lower.rsplit_once('.') else { return false };
    matches!(ext, "jpg" | "jpeg" | "jfif" | "png" | "bmp" | "gif" | "tif" | "tiff" | "webp" | "heic")
}

/// The order pictures are shown in, and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Rotation {
    order: Vec<String>,
    at: usize,
    seed: u64,
}

fn next_rand(seed: &mut u64) -> u64 {
    // xorshift64*: enough to shuffle pictures.
    let mut x = (*seed).max(1);
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *seed = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn shuffled(mut files: Vec<String>, seed: &mut u64) -> Vec<String> {
    for i in (1..files.len()).rev() {
        let j = (next_rand(seed) % (i as u64 + 1)) as usize;
        files.swap(i, j);
    }
    files
}

impl Rotation {
    /// `files` in name order, or shuffled from `seed`; `start` (the
    /// picture shown now, if it is one of them) comes first.
    pub fn new(mut files: Vec<String>, shuffle: bool, seed: u64, start: Option<&str>) -> Rotation {
        files.sort_by_key(|f| f.to_lowercase());
        files.dedup();
        let mut seed = seed;
        let order = if shuffle { shuffled(files, &mut seed) } else { files };
        let at = start.and_then(|s| order.iter().position(|f| f.eq_ignore_ascii_case(s))).unwrap_or(0);
        Rotation { order, at, seed }
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn current(&self) -> Option<&str> {
        self.order.get(self.at).map(String::as_str)
    }

    /// Move to the next picture. A shuffled show is shuffled again each
    /// time round, never showing the same picture twice in a row.
    pub fn advance(&mut self, shuffle: bool) -> Option<&str> {
        if self.order.is_empty() {
            return None;
        }
        self.at += 1;
        if self.at >= self.order.len() {
            self.at = 0;
            if shuffle && self.order.len() > 1 {
                let last = self.order.last().cloned();
                let order = std::mem::take(&mut self.order);
                self.order = shuffled(order, &mut self.seed);
                if self.order.first() == last.as_ref() {
                    self.order.swap(0, 1);
                }
            }
        }
        self.current()
    }
}

/// Where slideshow.ini says the slideshow's pictures are.
#[derive(Debug, Clone, PartialEq)]
pub enum IniRoot {
    Path(String),
    /// A shell item ID list, to be turned into a path by the shell.
    Pidl(Vec<u8>),
}

/// `%APPDATA%\Microsoft\Windows\Themes\slideshow.ini`'s folder.
pub fn ini_root(ini: &str) -> Option<IniRoot> {
    let value = |key: &str| {
        ini.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
        })
    };
    if let Some(p) = value("ImagesRootPath").filter(|p| !p.is_empty()) {
        return Some(IniRoot::Path(p));
    }
    value("ImagesRootPIDL").and_then(|b| base64(&b)).filter(|b| b.len() >= 2).map(IniRoot::Pidl)
}

/// Standard base64, padding optional.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let take = match chunk.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return None,
        };
        out.extend_from_slice(&n.to_be_bytes()[1..1 + take]);
    }
    Some(out)
}

/// A JPEG or PNG's size from its first bytes.
pub fn image_size(head: &[u8]) -> Option<(u32, u32)> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") && head.len() >= 24 {
        let be = |o: usize| u32::from_be_bytes([head[o], head[o + 1], head[o + 2], head[o + 3]]);
        return Some((be(16), be(20)));
    }
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    while i + 9 < head.len() {
        if head[i] != 0xFF {
            return None;
        }
        let marker = head[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([head[i + 2], head[i + 3]]) as usize;
        // Start of frame (but DHT, JPG and DAC, which share the range).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([head[i + 5], head[i + 6]]) as u32;
            let w = u16::from_be_bytes([head[i + 7], head[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// A Spotlight file that is a desktop picture: wide and big (the folder
/// also holds tiles, logos and portrait versions).
pub fn is_spotlight_picture(head: &[u8]) -> bool {
    image_size(head).is_some_and(|(w, h)| w >= 1280 && w > h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_folder_wins_then_spotlight_then_windows() {
        let win = WindowsBackground { kind: Some(2), folder: Some(r"C:\Pics".into()), interval_ms: Some(600_000), shuffle: Some(true) };
        assert_eq!(source("", r"D:\Mine", 0, false, &win), Source::Slideshow { folder: r"D:\Mine".into(), minutes: 1, shuffle: false });
        assert_eq!(source("spotlight", "", 30, true, &win), Source::Spotlight);
        assert_eq!(source("wexplorer", "", 30, true, &win), Source::Picture);
        assert_eq!(source("", "", 30, false, &win), Source::Slideshow { folder: r"C:\Pics".into(), minutes: 10, shuffle: true });
        let spot = WindowsBackground { kind: Some(3), ..Default::default() };
        assert_eq!(source("", "", 30, false, &spot), Source::Spotlight);
        // A slideshow whose folder can't be read is left to the picture.
        let lost = WindowsBackground { kind: Some(2), ..Default::default() };
        assert_eq!(source("", "", 30, false, &lost), Source::Picture);
        assert_eq!(source("", "", 30, false, &WindowsBackground::default()), Source::Picture);
    }

    #[test]
    fn a_rotation_goes_round_and_reshuffles() {
        let files: Vec<String> = ["b.jpg", "a.jpg", "c.png"].iter().map(|s| s.to_string()).collect();
        let mut r = Rotation::new(files.clone(), false, 1, None);
        assert_eq!(r.current(), Some("a.jpg"));
        assert_eq!(r.advance(false), Some("b.jpg"));
        assert_eq!(r.advance(false), Some("c.png"));
        assert_eq!(r.advance(false), Some("a.jpg"));
        // Starts at the picture already shown.
        assert_eq!(Rotation::new(files.clone(), false, 1, Some("C.PNG")).current(), Some("c.png"));
        let mut s = Rotation::new(files, true, 42, None);
        let mut last = s.current().unwrap().to_string();
        for _ in 0..30 {
            let now = s.advance(true).unwrap().to_string();
            assert_ne!(now, last, "the same picture twice");
            last = now;
        }
        assert_eq!(s.len(), 3);
        assert!(Rotation::new(Vec::new(), true, 1, None).advance(true).is_none());
    }

    #[test]
    fn reads_slideshow_ini_and_pictures() {
        assert_eq!(ini_root("[Slideshow]\nImagesRootPath=C:\\Users\\me\\Pictures\n"), Some(IniRoot::Path(r"C:\Users\me\Pictures".into())));
        assert_eq!(ini_root("[Slideshow]\r\nImagesRootPIDL=FAAfRA==\r\n"), Some(IniRoot::Pidl(vec![0x14, 0x00, 0x1F, 0x44])));
        assert_eq!(ini_root("[Slideshow]\n"), None);
        assert_eq!(base64("aGVsbG8"), Some(b"hello".to_vec()));
        assert_eq!(base64("aGVsbG8h"), Some(b"hello!".to_vec()));
        assert_eq!(base64("a"), None);
        assert!(is_image("Beach.JPG") && is_image("x.heic") && !is_image("notes.txt") && !is_image("jpg"));

        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((1920, 1080)));
        // SOI, an APP0 of 16 bytes, then SOF0 with 1080 x 1920 (portrait).
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpg.extend_from_slice(&[0; 14]);
        jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08, 0x07, 0x80, 0x04, 0x38, 0x03, 0, 0, 0, 0, 0, 0]);
        assert_eq!(image_size(&jpg), Some((1080, 1920)));
        assert!(!is_spotlight_picture(&jpg));
        assert!(is_spotlight_picture(&png));
        assert_eq!(image_size(b"GIF89a"), None);
    }
}
