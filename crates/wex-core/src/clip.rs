//! The Win+V / Win+. panel: clipboard history, emoji, kaomoji and symbols.
//!
//! Clipboard history itself is Windows' own (read through WinRT in the
//! shell); Windows does not let other programs read or set its pins, so the
//! panel keeps pins of its own ([`Pins`]), shown first. Emoji come from
//! Unicode's list (Emoji 15.0, what Windows 11's emoji font draws) with
//! CLDR's keywords for search.

use crate::i18n::{tr, tr_fmt};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Clipboard,
    Emoji,
    Kaomoji,
    Symbols,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Emoji, Tab::Kaomoji, Tab::Symbols, Tab::Clipboard];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Clipboard => tr("Clipboard"),
            Tab::Emoji => tr("Emoji"),
            Tab::Kaomoji => tr("Kaomoji"),
            Tab::Symbols => tr("Symbols"),
        }
    }
}

// ---------------------------------------------------------------- emoji

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Smileys,
    People,
    Nature,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl Group {
    pub const ALL: [Group; 9] = [
        Group::Smileys,
        Group::People,
        Group::Nature,
        Group::Food,
        Group::Travel,
        Group::Activities,
        Group::Objects,
        Group::Symbols,
        Group::Flags,
    ];

    fn from_key(k: &str) -> Option<Group> {
        Some(match k {
            "smileys" => Group::Smileys,
            "people" => Group::People,
            "nature" => Group::Nature,
            "food" => Group::Food,
            "travel" => Group::Travel,
            "activities" => Group::Activities,
            "objects" => Group::Objects,
            "symbols" => Group::Symbols,
            "flags" => Group::Flags,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Smileys => tr("Smileys and emotion"),
            Group::People => tr("People"),
            Group::Nature => tr("Animals and nature"),
            Group::Food => tr("Food and drink"),
            Group::Travel => tr("Travel and places"),
            Group::Activities => tr("Activities"),
            Group::Objects => tr("Objects"),
            Group::Symbols => tr("Symbols"),
            Group::Flags => tr("Flags"),
        }
    }

    /// A representative emoji for the group's tab.
    pub fn icon(self) -> &'static str {
        match self {
            Group::Smileys => "😀",
            Group::People => "👋",
            Group::Nature => "🐻",
            Group::Food => "🍔",
            Group::Travel => "🚗",
            Group::Activities => "⚽",
            Group::Objects => "💡",
            Group::Symbols => "❤️",
            Group::Flags => "🏁",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emoji {
    pub group: Group,
    pub text: &'static str,
    pub name: &'static str,
    /// Takes a skin tone (see [`with_tone`]).
    pub tone: bool,
    pub keywords: Vec<&'static str>,
}

const EMOJI_TSV: &str = include_str!("../../../assets/emoji/emoji.tsv");

/// Every emoji, in Unicode's (CLDR) order.
pub fn emoji() -> &'static [Emoji] {
    static ALL: OnceLock<Vec<Emoji>> = OnceLock::new();
    ALL.get_or_init(|| {
        EMOJI_TSV
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| {
                let mut f = l.split('\t');
                let group = Group::from_key(f.next()?)?;
                let text = f.next()?;
                let name = f.next()?;
                let tone = f.next()? == "t";
                let keywords = f.next().unwrap_or("").split(" | ").filter(|k| !k.is_empty()).collect();
                Some(Emoji { group, text, name, tone, keywords })
            })
            .collect()
    })
}

/// Skin tones: none, then light to dark (Fitzpatrick 1-2 to 6).
pub const TONES: [Option<char>; 6] = [None, Some('\u{1F3FB}'), Some('\u{1F3FC}'), Some('\u{1F3FD}'), Some('\u{1F3FE}'), Some('\u{1F3FF}')];

/// The emoji in skin tone `tone` (an index into [`TONES`]): the tone goes
/// after its first character, which then needs no presentation selector.
pub fn with_tone(e: &Emoji, tone: usize) -> String {
    let Some(Some(t)) = TONES.get(tone).copied().filter(|_| e.tone) else { return e.text.to_owned() };
    let mut chars = e.text.chars();
    let mut out = String::new();
    if let Some(first) = chars.next() {
        out.push(first);
    }
    out.push(t);
    let rest: String = chars.collect();
    out.push_str(rest.strip_prefix('\u{FE0F}').unwrap_or(&rest));
    out
}

/// How well `query` (lowercase words) matches: 0 for no match; names before
/// keywords, word starts before the middle of words.
fn score(query: &[String], name: &str, keywords: &[&str]) -> u32 {
    let name = name.to_lowercase();
    let mut total = 0;
    for q in query {
        let word_start = name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q.as_str()));
        let s = if name.starts_with(q.as_str()) {
            40
        } else if word_start {
            30
        } else if keywords.iter().any(|k| k.to_lowercase().starts_with(q.as_str())) {
            20
        } else if name.contains(q.as_str()) {
            10
        } else {
            return 0;
        };
        total += s;
    }
    total
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// Emoji matching `query`, best first (indices into [`emoji`]); all of them,
/// in order, for an empty query.
pub fn search_emoji(query: &str) -> Vec<usize> {
    let q = words(query);
    let all = emoji();
    if q.is_empty() {
        return (0..all.len()).collect();
    }
    let mut hits: Vec<(u32, usize)> =
        all.iter().enumerate().filter_map(|(i, e)| Some((score(&q, e.name, &e.keywords), i)).filter(|(s, _)| *s > 0)).collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|(_, i)| i).collect()
}

/// The first emoji of each group (indices into [`emoji`]).
pub fn group_starts() -> Vec<(Group, usize)> {
    let mut out: Vec<(Group, usize)> = Vec::new();
    for (i, e) in emoji().iter().enumerate() {
        if out.last().map(|(g, _)| *g) != Some(e.group) {
            out.push((e.group, i));
        }
    }
    out
}

// ---------------------------------------------------------------- kaomoji and symbols

/// Kaomoji, with words to find them by.
pub const KAOMOJI: &[(&str, &str)] = &[
    ("(◕‿◕)", "happy smile"),
    ("(＾▽＾)", "happy joy"),
    ("ヽ(•‿•)ノ", "happy cheer yay"),
    ("(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "excited sparkle yay"),
    ("٩(◕‿◕)۶", "happy cheer"),
    ("(✿◠‿◠)", "cute flower smile"),
    ("(≧◡≦)", "cute happy"),
    ("(´｡• ᵕ •｡`)", "cute shy"),
    ("(っ˘ω˘ς)", "sleepy cute"),
    ("(￣▽￣)ノ", "hi wave hello"),
    ("(・ω・)ノ", "hi wave hello"),
    ("ヾ(・ω・)ﾉ", "bye wave"),
    ("(づ｡◕‿‿◕｡)づ", "hug"),
    ("(っ◔◡◔)っ", "hug give"),
    ("(♥ω♥*)", "love heart"),
    ("(´∀｀)♡", "love heart"),
    ("(｡♥‿♥｡)", "love in love"),
    ("(˘³˘)♥", "kiss love"),
    ("(╥﹏╥)", "cry sad tears"),
    ("(ಥ﹏ಥ)", "cry sad"),
    ("(；︵；)", "sad cry"),
    ("(´・ω・`)", "sad disappointed"),
    ("(◞‸◟)", "sad down"),
    ("(＃`Д´)", "angry mad"),
    ("(ノಠ益ಠ)ノ彡┻━┻", "table flip angry rage"),
    ("(╯°□°)╯︵ ┻━┻", "table flip"),
    ("┬─┬ノ( º _ ºノ)", "table put back calm"),
    ("ಠ_ಠ", "disapproval look stare"),
    ("(¬_¬)", "suspicious side eye"),
    ("(・_・;)", "nervous sweat awkward"),
    ("(°ロ°)", "shocked surprised"),
    ("Σ(°△°|||)", "shocked scared"),
    ("(⊙_⊙)", "surprised stare"),
    ("¯\\_(ツ)_/¯", "shrug whatever dunno"),
    ("( ͡° ͜ʖ ͡°)", "lenny smirk"),
    ("(•_•) ( •_•)>⌐■-■ (⌐■_■)", "deal with it sunglasses cool"),
    ("(⌐■_■)", "cool sunglasses"),
    ("ᕦ(ò_óˇ)ᕤ", "strong flex muscle"),
    ("(ง'̀-'́)ง", "fight ready"),
    ("(￣ー￣)ゞ", "salute"),
    ("(＾◡＾)っ✂", "scissors cut"),
    ("(=^･ω･^=)", "cat"),
    ("ʕ•ᴥ•ʔ", "bear"),
    ("∪･ω･∪", "dog"),
    ("(・⊝・)", "bird penguin"),
    ("( ˘▽˘)っ♨", "tea coffee hot drink"),
    ("(っ˘ڡ˘ς)", "yummy food eat"),
    ("( ˙꒳˙ )", "blank cute"),
    ("(－_－) zzZ", "sleep tired"),
    ("(*≧ω≦)", "excited"),
    ("o(≧▽≦)o", "excited happy"),
    ("(•̀ᴗ•́)و ̑̑", "determined good job"),
    ("(๑•̀ㅂ•́)و✧", "determined fighting"),
    ("(´-ω-`)", "relieved calm"),
    ("(〃＾▽＾〃)", "blush embarrassed"),
    ("(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "blush shy"),
    ("(￣ω￣;)", "awkward"),
    ("(o_O)", "confused"),
    ("(・・?)", "confused question"),
    ("m(_ _)m", "sorry bow thanks"),
];

/// Symbols in groups.
pub const SYMBOLS: &[(&str, &str)] = &[
    ("Punctuation", "… – — · • ‚ „ “ ” ‘ ’ « » ‹ › ¡ ¿ § ¶ † ‡ ‰ ′ ″ ‽ ⁂ ※"),
    ("Currency", "€ £ ¥ ¢ $ ₹ ₽ ₩ ₪ ₫ ₺ ₴ ₦ ₱ ₿ ¤ ƒ ₣ ₤ ₡ ₲ ₵ ₸"),
    ("Math", "± × ÷ ≠ ≈ ≡ ≤ ≥ ∞ √ ∛ ∑ ∏ ∫ ∂ ∆ ∇ ∈ ∉ ∩ ∪ ⊂ ⊃ ⊆ ⊇ ∀ ∃ ∅ ¬ ∧ ∨ ° ‰ ½ ⅓ ¼ ¾ ² ³ ¹ π µ"),
    ("Arrows", "← → ↑ ↓ ↔ ↕ ⇐ ⇒ ⇑ ⇓ ⇔ ↖ ↗ ↘ ↙ ↩ ↪ ⤴ ⤵ ⟵ ⟶ ➜ ➔ ⮕"),
    ("Latin", "À Á Â Ã Ä Å Æ Ç È É Ê Ë Ì Í Î Ï Ñ Ò Ó Ô Õ Ö Ø Œ Ù Ú Û Ü Ý ß à á â ã ä å æ ç è é ê ë ì í î ï ñ ò ó ô õ ö ø œ ù ú û ü ý ÿ"),
    ("Greek", "α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω Α Β Γ Δ Θ Λ Ξ Π Σ Φ Ψ Ω"),
    ("Other", "© ® ™ ℠ ℃ ℉ № ℮ ♠ ♣ ♥ ♦ ★ ☆ ✓ ✔ ✗ ✘ ☐ ☑ ☒ ♪ ♫ ☀ ☁ ☂ ☎ ⌘ ⌥ ⇧ ⏎ ⌫"),
];

/// Every symbol with its group, in order.
pub fn symbols() -> Vec<(&'static str, &'static str)> {
    SYMBOLS.iter().flat_map(|(g, s)| s.split(' ').filter(|c| !c.is_empty()).map(move |c| (*g, c))).collect()
}

pub fn search_kaomoji(query: &str) -> Vec<usize> {
    let q = words(query);
    KAOMOJI
        .iter()
        .enumerate()
        .filter(|(_, (_, words))| q.iter().all(|w| words.split(' ').any(|k| k.starts_with(w.as_str()))))
        .map(|(i, _)| i)
        .collect()
}

// ---------------------------------------------------------------- recent

/// Recently used emoji, kaomoji and symbols (most recent first).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recent {
    pub items: Vec<String>,
}

impl Recent {
    pub const MAX: usize = 32;

    pub fn used(&mut self, s: &str) {
        self.items.retain(|x| x != s);
        self.items.insert(0, s.to_owned());
        self.items.truncate(Self::MAX);
    }
}

// ---------------------------------------------------------------- clipboard

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipKind {
    Text(String),
    /// A picture, with its size in pixels.
    Image {
        w: u32,
        h: u32,
    },
    /// Copied files and folders (full paths).
    Files(Vec<String>),
    /// Something else (only its formats are known).
    Other(String),
}

/// One item of clipboard history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// Windows' id for it, or "pin:N" for a pin of ours no longer in history.
    pub id: String,
    pub kind: ClipKind,
    pub pinned: bool,
}

/// At most this many characters of a text clip are shown.
pub const PREVIEW_CHARS: usize = 280;

impl Clip {
    /// What its card shows: text (trimmed, whitespace runs folded, at most
    /// [`PREVIEW_CHARS`]), or a description.
    pub fn preview(&self) -> String {
        match &self.kind {
            ClipKind::Text(t) => {
                let mut out = String::new();
                let mut blank = false;
                for line in t.trim().lines() {
                    let line = line.trim_end();
                    if line.trim().is_empty() {
                        blank = true;
                        continue;
                    }
                    if !out.is_empty() {
                        out.push('\n');
                        if blank {
                            out.push('\n');
                        }
                    }
                    blank = false;
                    out.push_str(line);
                    if out.chars().count() > PREVIEW_CHARS {
                        break;
                    }
                }
                if out.chars().count() > PREVIEW_CHARS {
                    out = out.chars().take(PREVIEW_CHARS).collect::<String>() + "…";
                }
                out
            }
            ClipKind::Image { w, h } => tr_fmt("Picture, {w} × {h}", &[("w", w), ("h", h)]),
            ClipKind::Files(f) => match f.as_slice() {
                [one] => one.rsplit(['\\', '/']).next().unwrap_or(one).to_owned(),
                many => tr_fmt("{n} items", &[("n", &many.len())]),
            },
            ClipKind::Other(what) => what.clone(),
        }
    }

    /// Text to find it by.
    fn haystack(&self) -> String {
        match &self.kind {
            ClipKind::Text(t) => t.to_lowercase(),
            ClipKind::Files(f) => f.join(" ").to_lowercase(),
            _ => self.preview().to_lowercase(),
        }
    }
}

/// Clips matching `query` (every word somewhere), pinned first, otherwise
/// in history order (indices into `clips`).
pub fn filter_clips(clips: &[Clip], query: &str) -> Vec<usize> {
    let q = words(query);
    let mut out: Vec<usize> = (0..clips.len())
        .filter(|&i| {
            let h = clips[i].haystack();
            q.iter().all(|w| h.contains(w.as_str()))
        })
        .collect();
    out.sort_by_key(|&i| !clips[i].pinned);
    out
}

/// A pin of ours: what it holds, so it outlives Windows' history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    /// Windows' id while the item is still in its history.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A picture saved next to the pins file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pins {
    pub pins: Vec<Pin>,
}

impl Pins {
    pub const MAX: usize = 25;

    /// The pin for a history item: by Windows' id, else by the same text.
    pub fn find(&self, clip: &Clip) -> Option<usize> {
        self.pins.iter().position(|p| {
            p.id == clip.id
                || match &clip.kind {
                    ClipKind::Text(t) => p.text.as_deref() == Some(t.as_str()),
                    ClipKind::Files(f) => !f.is_empty() && p.files == *f,
                    _ => false,
                }
        })
    }

    /// Mark history items that are pinned, and add pins no longer in history
    /// at the front (text and files; pictures need their file).
    pub fn merge(&self, history: Vec<Clip>) -> Vec<Clip> {
        let mut clips = history;
        let mut found = vec![false; self.pins.len()];
        for c in clips.iter_mut() {
            if let Some(i) = self.find(c) {
                c.pinned = true;
                found[i] = true;
            }
        }
        let missing: Vec<Clip> = self
            .pins
            .iter()
            .enumerate()
            .filter(|(i, _)| !found[*i])
            .filter_map(|(i, p)| {
                let kind = if let Some(t) = &p.text {
                    ClipKind::Text(t.clone())
                } else if !p.files.is_empty() {
                    ClipKind::Files(p.files.clone())
                } else if p.image.is_some() {
                    ClipKind::Other("Pinned picture".into())
                } else {
                    return None;
                };
                Some(Clip { id: format!("pin:{i}"), kind, pinned: true })
            })
            .collect();
        clips.splice(0..0, missing);
        clips
    }

    /// Pin or unpin; false when there is no room for another pin.
    pub fn toggle(&mut self, clip: &Clip, image_file: Option<String>) -> bool {
        if let Some(i) = self.find(clip) {
            self.pins.remove(i);
            return true;
        }
        if let Some(i) = clip.id.strip_prefix("pin:").and_then(|n| n.parse::<usize>().ok()) {
            if i < self.pins.len() {
                self.pins.remove(i);
            }
            return true;
        }
        if self.pins.len() >= Self::MAX {
            return false;
        }
        let mut pin = Pin { id: clip.id.clone(), text: None, image: None, files: Vec::new() };
        match &clip.kind {
            ClipKind::Text(t) => pin.text = Some(t.clone()),
            ClipKind::Files(f) => pin.files = f.clone(),
            ClipKind::Image { .. } => pin.image = image_file,
            ClipKind::Other(_) => {}
        }
        self.pins.insert(0, pin);
        true
    }
}

// ---------------------------------------------------------------- grid

/// A grid of equal cells, for emoji, kaomoji and symbols: cell `i` at row
/// `i / cols`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub area: Rect,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: usize,
    pub count: usize,
}

impl Grid {
    /// Square cells of about `cell`.
    pub fn new(area: Rect, cell: f32, count: usize) -> Grid {
        let g = Grid::rows_of(area, cell, cell, count);
        Grid { cell_h: g.cell_w, ..g }
    }

    /// Cells at least `min_w` wide (the spare width spread over them) and
    /// `h` high.
    pub fn rows_of(area: Rect, min_w: f32, h: f32, count: usize) -> Grid {
        let cols = ((area.w / min_w).floor() as usize).max(1);
        Grid { area, cell_w: area.w / cols as f32, cell_h: h, cols, count }
    }

    pub fn rows(&self) -> usize {
        self.count.div_ceil(self.cols)
    }

    pub fn content_height(&self) -> f32 {
        self.rows() as f32 * self.cell_h
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.area.h).max(0.0)
    }

    /// Cell `i`, scrolled up by `scroll`.
    pub fn rect(&self, i: usize, scroll: f32) -> Rect {
        let (r, c) = (i / self.cols, i % self.cols);
        Rect::new(self.area.x + c as f32 * self.cell_w, self.area.y + r as f32 * self.cell_h - scroll, self.cell_w, self.cell_h)
    }

    pub fn at(&self, x: f32, y: f32, scroll: f32) -> Option<usize> {
        if !self.area.contains(crate::Point::new(x, y)) {
            return None;
        }
        let c = ((x - self.area.x) / self.cell_w) as usize;
        let r = ((y - self.area.y + scroll) / self.cell_h) as usize;
        let i = r * self.cols + c.min(self.cols - 1);
        (i < self.count).then_some(i)
    }

    /// The cells at least partly in view.
    pub fn visible(&self, scroll: f32) -> std::ops::Range<usize> {
        let first = (scroll / self.cell_h).floor().max(0.0) as usize * self.cols;
        let last = (((scroll + self.area.h) / self.cell_h).ceil() as usize + 1) * self.cols;
        first.min(self.count)..last.min(self.count)
    }

    /// Arrow keys: the cell `dx` across and `dy` down from `i`, kept in the grid.
    pub fn step(&self, i: usize, dx: i32, dy: i32) -> usize {
        if self.count == 0 {
            return 0;
        }
        let n = i as i64 + dx as i64 + dy as i64 * self.cols as i64;
        if dy != 0 && !(0..self.count as i64).contains(&n) {
            return i;
        }
        n.clamp(0, self.count as i64 - 1) as usize
    }

    /// The scroll that keeps cell `i` in view.
    pub fn scroll_to(&self, i: usize, scroll: f32) -> f32 {
        let top = (i / self.cols) as f32 * self.cell_h;
        let s = if top < scroll {
            top
        } else if top + self.cell_h > scroll + self.area.h {
            top + self.cell_h - self.area.h
        } else {
            scroll
        };
        s.clamp(0.0, self.max_scroll())
    }
}

/// What the panel keeps between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub pins: Pins,
    pub recent: Recent,
    /// The skin tone last chosen (an index into [`TONES`]).
    pub tone: usize,
}

impl Saved {
    pub fn from_json(s: &str) -> Saved {
        let mut v: Saved = serde_json::from_str(s).unwrap_or_default();
        v.tone = v.tone.min(TONES.len() - 1);
        v.pins.pins.truncate(Pins::MAX);
        v.recent.items.truncate(Recent::MAX);
        v
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_load_in_groups() {
        let all = emoji();
        assert!(all.len() > 1800, "{}", all.len());
        assert_eq!(all[0].text, "😀");
        let starts = group_starts();
        assert_eq!(starts.iter().map(|(g, _)| *g).collect::<Vec<_>>(), Group::ALL.to_vec());
        assert!(all.iter().any(|e| e.tone));
        assert!(all.iter().all(|e| !e.name.is_empty()));
    }

    #[test]
    fn search_finds_by_name_and_keyword() {
        let all = emoji();
        let first = |q: &str| all[search_emoji(q)[0]].text;
        assert_eq!(first("grinning"), "😀");
        assert_eq!(first("lol").chars().count(), 1);
        assert!(search_emoji("lol").iter().any(|&i| all[i].text == "😂"));
        assert!(search_emoji("thumbs up").iter().take(3).any(|&i| all[i].text == "👍"));
        assert!(search_emoji("zzzzqq").is_empty());
        assert_eq!(search_emoji("").len(), all.len());
    }

    #[test]
    fn tones_go_after_the_first_character() {
        let thumbs = emoji().iter().find(|e| e.text == "👍").unwrap();
        assert!(thumbs.tone);
        assert_eq!(with_tone(thumbs, 0), "👍");
        assert_eq!(with_tone(thumbs, 3), "👍\u{1F3FD}");
        // A presentation selector after the first character goes.
        let hand = emoji().iter().find(|e| e.text == "✌️").unwrap();
        assert_eq!(with_tone(hand, 1), "✌\u{1F3FB}");
        let grin = &emoji()[0];
        assert!(!grin.tone);
        assert_eq!(with_tone(grin, 2), "😀");
    }

    #[test]
    fn kaomoji_and_symbols() {
        assert!(search_kaomoji("shrug").iter().any(|&i| KAOMOJI[i].0 == "¯\\_(ツ)_/¯"));
        assert_eq!(search_kaomoji("").len(), KAOMOJI.len());
        let s = symbols();
        assert!(s.iter().any(|(g, c)| *g == "Currency" && *c == "€"));
        assert!(s.iter().all(|(_, c)| !c.contains(' ')));
    }

    #[test]
    fn recent_keeps_the_newest_once() {
        let mut r = Recent::default();
        r.used("a");
        r.used("b");
        r.used("a");
        assert_eq!(r.items, ["a", "b"]);
        for i in 0..40 {
            r.used(&i.to_string());
        }
        assert_eq!(r.items.len(), Recent::MAX);
        assert_eq!(r.items[0], "39");
    }

    fn text(id: &str, t: &str) -> Clip {
        Clip { id: id.into(), kind: ClipKind::Text(t.into()), pinned: false }
    }

    #[test]
    fn previews() {
        let c = text("1", "  first line   \n\n\n  second\n");
        assert_eq!(c.preview(), "first line\n\n  second");
        let long = text("2", &"x".repeat(1000));
        assert_eq!(long.preview().chars().count(), PREVIEW_CHARS + 1);
        let files = Clip { id: "3".into(), kind: ClipKind::Files(vec![r"C:\a\b.txt".into()]), pinned: false };
        assert_eq!(files.preview(), "b.txt");
        let pic = Clip { id: "4".into(), kind: ClipKind::Image { w: 800, h: 600 }, pinned: false };
        assert_eq!(pic.preview(), "Picture, 800 × 600");
    }

    #[test]
    fn pins_outlive_history_and_come_first() {
        let mut pins = Pins::default();
        let a = text("a", "alpha");
        assert!(pins.toggle(&a, None));
        // Windows forgot it (new id after a restart): matched by text.
        let merged = pins.merge(vec![text("x", "other"), text("z", "alpha")]);
        assert_eq!(merged.len(), 2);
        assert!(merged[1].pinned);
        // Gone from history altogether: shown from the pin, first.
        let merged = pins.merge(vec![text("x", "other")]);
        assert_eq!(merged[0], Clip { id: "pin:0".into(), kind: ClipKind::Text("alpha".into()), pinned: true });
        let order = filter_clips(&merged, "");
        assert_eq!(order, [0, 1]);
        assert_eq!(filter_clips(&merged, "OTH"), [1]);
        // Unpinning the stand-in removes the pin.
        assert!(pins.toggle(&merged[0], None));
        assert!(pins.pins.is_empty());
        for i in 0..Pins::MAX {
            assert!(pins.toggle(&text(&i.to_string(), &i.to_string()), None));
        }
        assert!(!pins.toggle(&text("more", "more"), None));
    }

    #[test]
    fn grid_layout_and_keys() {
        let g = Grid::new(Rect::new(10.0, 50.0, 330.0, 200.0), 40.0, 25);
        assert_eq!(g.cols, 8);
        assert!((g.cell_w - 41.25).abs() < 1e-3 && g.cell_w == g.cell_h);
        assert_eq!(g.rows(), 4);
        assert_eq!(g.at(10.0 + 41.25 * 2.5, 50.0 + 41.25 * 1.5, 0.0), Some(10));
        assert_eq!(g.at(10.0 + 41.25 * 2.5, 50.0 + 41.25 * 0.5, 41.25), Some(10));
        assert_eq!(g.at(300.0, 50.0 + 41.25 * 3.5, 0.0), None);
        assert_eq!(g.step(0, -1, 0), 0);
        assert_eq!(g.step(0, 1, 0), 1);
        assert_eq!(g.step(3, 0, 1), 11);
        assert_eq!(g.step(20, 0, 1), 20);
        assert_eq!(g.step(24, 1, 0), 24);
        let s = g.scroll_to(24, 0.0);
        assert!(g.rect(24, s).bottom() <= g.area.bottom() + 1e-3);
        assert_eq!(g.scroll_to(0, s), 0.0);
        assert_eq!(g.visible(0.0), 0..25);
        let rows = Grid::rows_of(Rect::new(0.0, 0.0, 360.0, 100.0), 110.0, 40.0, 10);
        assert_eq!((rows.cols, rows.cell_w, rows.cell_h), (3, 120.0, 40.0));
        assert_eq!(rows.max_scroll(), 60.0);
    }

    #[test]
    fn saved_round_trips_and_tolerates_junk() {
        let mut s = Saved { tone: 2, ..Default::default() };
        s.recent.used("😀");
        assert!(s.pins.toggle(&text("a", "alpha"), None));
        assert_eq!(Saved::from_json(&s.to_json()), s);
        assert_eq!(Saved::from_json("not json"), Saved::default());
        assert_eq!(Saved::from_json(r#"{"tone": 99}"#).tone, TONES.len() - 1);
    }
}
