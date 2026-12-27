//! Notes that stick to things (M22), independent of Windows: a note
//! belongs to a document, a folder, an app or a website, and shows on the
//! windows that have that thing open. This module keeps the notes, decides
//! which windows they belong on, follows renames done in Files, and places
//! each note's tab and card on its window.

use serde::{Deserialize, Serialize};

use crate::geom::PxRect;
use crate::shelf::{file_name, host_of, under};
use crate::Rect;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "of", rename_all = "lowercase")]
pub enum Target {
    /// A file, whichever app opens it.
    Document(String),
    /// A folder, in Files.
    Folder(String),
    /// Every window of an app (its taskbar app id, such as
    /// `exe:c:\windows\system32\notepad.exe` or a Store app's id).
    App(String),
    /// A website: its host without "www." ("github.com"), and any site
    /// below it.
    Site(String),
}

impl Target {
    /// What the note is on, in words: "report.docx", "github.com".
    pub fn label(&self, app_name: impl Fn(&str) -> String) -> String {
        match self {
            Target::Document(p) | Target::Folder(p) => file_name(p).to_owned(),
            Target::App(a) => app_name(a),
            Target::Site(h) => h.clone(),
        }
    }

    /// The file or folder it is on, for those.
    pub fn path(&self) -> Option<&str> {
        match self {
            Target::Document(p) | Target::Folder(p) => Some(p),
            _ => None,
        }
    }

    pub fn kind_word(&self) -> &'static str {
        match self {
            Target::Document(_) => "document",
            Target::Folder(_) => "folder",
            Target::App(_) => "app",
            Target::Site(_) => "website",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tint {
    #[default]
    Yellow,
    Pink,
    Blue,
    Green,
    Purple,
}

impl Tint {
    pub const ALL: [Tint; 5] = [Tint::Yellow, Tint::Pink, Tint::Blue, Tint::Green, Tint::Purple];

    /// The paper colour (light, so dark text reads on it in both themes).
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Tint::Yellow => (0xFF, 0xE8, 0x8A),
            Tint::Pink => (0xFF, 0xC6, 0xD9),
            Tint::Blue => (0xBF, 0xE0, 0xFF),
            Tint::Green => (0xC8, 0xF0, 0xC0),
            Tint::Purple => (0xE0, 0xD0, 0xFF),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tint::Yellow => "Yellow",
            Tint::Pink => "Pink",
            Tint::Blue => "Blue",
            Tint::Green => "Green",
            Tint::Purple => "Purple",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub target: Target,
    pub text: String,
    #[serde(default)]
    pub tint: Tint,
    /// Shown as a card (else only its tab).
    #[serde(default)]
    pub open: bool,
    /// Seconds since 1970.
    pub created: u64,
    pub updated: u64,
}

impl Note {
    /// The tab's words: the first line, shortened.
    pub fn headline(&self) -> String {
        let first = self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        if first.is_empty() {
            return "Empty note".into();
        }
        let mut s: String = first.chars().take(28).collect();
        if first.chars().count() > 28 {
            s.push('\u{2026}');
        }
        s
    }
}

/// What is known about a window, for finding its notes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowFacts {
    /// Its taskbar app id.
    pub app: String,
    pub title: String,
    /// For a Files window: the folder it shows.
    pub folder: Option<String>,
    /// For a browser: the address in its address bar, when it can be read.
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub next_id: u64,
}

fn norm(p: &str) -> &str {
    p.trim_end_matches(['\\', '/'])
}

/// Whether `word` stands on its own in `hay` (both lowercase): not inside
/// a longer name, so "a.txt" is not found in "data.txt".
fn whole(hay: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(i) = hay[from..].find(word) {
        let at = from + i;
        let before = hay[..at].chars().next_back();
        let after = hay[at + word.len()..].chars().next();
        // An extension may follow a bare stem ("report" in "report.docx").
        let ok_after = after.is_none_or(|c| !part(c) && c != '.');
        if before.is_none_or(|c| !part(c)) && ok_after {
            return true;
        }
        from = at + word.len().max(1);
        while !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

/// Whether a window titled `title` shows the document at `path`: its file
/// name stands on its own in the title (or, for apps that hide extensions,
/// its name without one, before a " - " separator, three letters or more).
pub fn title_shows(title: &str, path: &str) -> bool {
    let title = title.to_lowercase();
    let name = file_name(path).to_lowercase();
    if whole(&title, &name) {
        return true;
    }
    let stem = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => return false,
    };
    if stem.chars().count() < 3 {
        return false;
    }
    let shown = title.trim_start_matches(['*', '\u{25CF}', ' ']);
    [" - ", " \u{2013} ", " \u{2014} ", " | "]
        .iter()
        .any(|sep| shown.split(sep).next().is_some_and(|head| head.trim().trim_end_matches(['*', '\u{2022}', ' ']) == stem))
}

/// The document a window's title names, as the title shows it
/// ("report.docx - Word" gives "report.docx", "*notes - Notepad" gives
/// "notes"); None when the title has no " - " style separator.
pub fn document_in_title(title: &str) -> Option<String> {
    let shown = title.trim().trim_start_matches(['*', '\u{25CF}', '\u{2022}', ' ']);
    let head = [" - ", " \u{2013} ", " \u{2014} ", " | "]
        .iter()
        .filter_map(|sep| shown.split_once(sep).map(|(h, _)| h))
        .min_by_key(|h| h.len())?;
    let head = head.trim().trim_end_matches(['*', '\u{2022}', ' ']);
    (!head.is_empty() && !head.contains(['\\', '/', ':'])).then(|| head.to_owned())
}

/// Whether `name` looks like a file name with an extension ("a.txt").
pub fn has_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()))
}

impl Target {
    /// Whether this target is what `w` has open.
    pub fn matches(&self, w: &WindowFacts) -> bool {
        match self {
            Target::App(a) => !a.is_empty() && a.eq_ignore_ascii_case(&w.app),
            Target::Folder(p) => w.folder.as_deref().is_some_and(|f| norm(f).eq_ignore_ascii_case(norm(p))),
            // In Files a document's note shows on the file, not the window.
            Target::Document(p) => w.folder.is_none() && title_shows(&w.title, p),
            Target::Site(h) => w.url.as_deref().and_then(host_of).is_some_and(|got| got == *h || got.ends_with(&format!(".{h}"))),
        }
    }
}

impl Notes {
    pub fn parse(text: &str) -> Notes {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    pub fn add(&mut self, target: Target, text: &str, now: u64) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        // A new colour each time, so notes side by side tell apart.
        let tint = Tint::ALL[self.notes.len() % Tint::ALL.len()];
        self.notes.push(Note { id, target, text: text.to_owned(), tint, open: true, created: now, updated: now });
        id
    }

    pub fn get(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    pub fn set_text(&mut self, id: u64, text: &str, now: u64) -> bool {
        match self.get_mut(id) {
            Some(n) if n.text != text => {
                n.text = text.to_owned();
                n.updated = now;
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: u64) -> Option<Note> {
        let i = self.notes.iter().position(|n| n.id == id)?;
        Some(self.notes.remove(i))
    }

    /// The notes for a window, oldest first.
    pub fn for_window(&self, w: &WindowFacts) -> Vec<&Note> {
        self.notes.iter().filter(|n| n.target.matches(w)).collect()
    }

    /// Notes on a file or folder (for Files' marks).
    pub fn on_path(&self, path: &str) -> impl Iterator<Item = &Note> {
        let p = norm(path).to_owned();
        self.notes.iter().filter(move |n| match &n.target {
            Target::Document(d) | Target::Folder(d) => norm(d).eq_ignore_ascii_case(&p),
            _ => false,
        })
    }

    /// A file or folder was renamed or moved in Files: its notes, and the
    /// notes of anything inside a moved folder, follow it.
    pub fn renamed(&mut self, from: &str, to: &str) -> bool {
        let mut any = false;
        for n in &mut self.notes {
            if let Target::Document(p) | Target::Folder(p) = &mut n.target {
                if let Some(rest) = under(p, from) {
                    *p = format!("{}{rest}", norm(to));
                    any = true;
                }
            }
        }
        any
    }
}

// ---- Placement ----

/// A tab's size (DIPs).
pub const TAB_W: f32 = 176.0;
pub const TAB_H: f32 = 28.0;
/// A card's size (DIPs).
pub const CARD_W: f32 = 260.0;
pub const CARD_H: f32 = 200.0;
/// Space left for a window's caption buttons at its top right (DIPs).
pub const CAPTION_RIGHT: f32 = 150.0;

/// Where note `i` of a window at `win` (pixels) puts its tab and card, at
/// `scale`, kept inside the monitor's work area `work` (pixels). Tabs hang
/// from the window's top edge like bookmarks, right to left after the
/// caption buttons; a card opens below its tab, inside the window.
pub fn place(win: PxRect, work: PxRect, i: usize, scale: f32) -> (PxRect, PxRect) {
    let px = |d: f32| (d * scale).round() as i32;
    let (tw, th, cw, ch) = (px(TAB_W), px(TAB_H), px(CARD_W), px(CARD_H));
    let gap = px(8.0);
    let right = win.right - px(CAPTION_RIGHT) - i as i32 * (tw + gap);
    let left = right - tw;
    // Above the window when there is room, else just inside its top.
    let top = if win.top - th + px(4.0) >= work.top { win.top - th + px(4.0) } else { win.top + px(36.0) };
    let clamp = |l: i32, w: i32| l.clamp(work.left, (work.right - w).max(work.left));
    let tab_l = clamp(left, tw);
    let tab = PxRect::new(tab_l, top, tab_l + tw, top + th);
    let card_l = clamp(tab.right - cw, cw);
    let card_t = (tab.bottom + px(4.0)).min(work.bottom - ch).max(work.top);
    (tab, PxRect::new(card_l, card_t, card_l + cw, card_t + ch))
}

/// The card's pieces, in DIPs relative to the card.
#[derive(Debug, Clone, PartialEq)]
pub struct CardLayout {
    /// The header: what the note is on.
    pub head: Rect,
    pub tints: Vec<Rect>,
    pub fold: Rect,
    pub delete: Rect,
    /// The text box.
    pub text: Rect,
}

pub fn card_layout() -> CardLayout {
    let tints = (0..Tint::ALL.len()).map(|i| Rect::new(12.0 + i as f32 * 22.0, CARD_H - 30.0, 16.0, 16.0)).collect();
    CardLayout {
        head: Rect::new(12.0, 6.0, CARD_W - 84.0, 26.0),
        tints,
        fold: Rect::new(CARD_W - 68.0, 4.0, 28.0, 28.0),
        delete: Rect::new(CARD_W - 36.0, 4.0, 28.0, 28.0),
        text: Rect::new(10.0, 36.0, CARD_W - 20.0, CARD_H - 36.0 - 40.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(app: &str, title: &str) -> WindowFacts {
        WindowFacts { app: app.into(), title: title.into(), ..Default::default() }
    }

    #[test]
    fn document_names_from_titles() {
        assert_eq!(document_in_title("report.docx - Word").as_deref(), Some("report.docx"));
        assert_eq!(document_in_title("*notes - Notepad").as_deref(), Some("notes"));
        assert_eq!(document_in_title("\u{25CF} main.rs \u{2014} wexplorer \u{2014} Code").as_deref(), Some("main.rs"));
        assert_eq!(document_in_title("Settings"), None);
        assert!(has_extension("a.txt") && has_extension("Report.docx"));
        assert!(!has_extension("notes") && !has_extension(".bashrc") && !has_extension("v1.2 beta"));
    }

    #[test]
    fn documents_by_title() {
        assert!(title_shows("report.docx - Word", r"C:\Docs\Report.docx"));
        assert!(title_shows("*notes.txt - Notepad", r"C:\notes.txt"));
        assert!(!title_shows("data.txt - Notepad", r"C:\a.txt"));
        assert!(!title_shows("notes.txt.bak - Notepad", r"C:\notes.txt"));
        // Word with extensions hidden.
        assert!(title_shows("Report - Word", r"C:\Docs\report.docx"));
        assert!(title_shows("\u{25CF} report \u{2014} Code", r"C:\report.md"));
        assert!(!title_shows("Reports - Word", r"C:\report.docx"));
        assert!(!title_shows("ab - Word", r"C:\ab.docx"), "too short to trust");
        assert!(title_shows("main.rs - wexplorer-rs - Visual Studio Code", r"C:\src\main.rs"));
    }

    #[test]
    fn which_notes_a_window_gets() {
        let mut n = Notes::default();
        let doc = n.add(Target::Document(r"C:\Docs\plan.txt".into()), "call Sam", 1);
        let app = n.add(Target::App(r"exe:c:\windows\system32\notepad.exe".into()), "notepad note", 1);
        let dir = n.add(Target::Folder(r"C:\Docs\".into()), "tidy this", 1);
        let site = n.add(Target::Site("github.com".into()), "review PRs", 1);
        let np = facts(r"EXE:C:\Windows\System32\notepad.exe", "plan.txt - Notepad");
        let ids: Vec<u64> = n.for_window(&np).iter().map(|x| x.id).collect();
        assert_eq!(ids, vec![doc, app]);
        let files = WindowFacts { folder: Some(r"c:\docs".into()), title: "plan.txt".into(), ..Default::default() };
        assert_eq!(n.for_window(&files).iter().map(|x| x.id).collect::<Vec<_>>(), vec![dir]);
        let browser = WindowFacts { url: Some("https://gist.github.com/x".into()), title: "Gist".into(), ..Default::default() };
        assert_eq!(n.for_window(&browser).iter().map(|x| x.id).collect::<Vec<_>>(), vec![site]);
        let other = WindowFacts { url: Some("https://notgithub.com".into()), ..Default::default() };
        assert!(n.for_window(&other).is_empty());
        assert_eq!(n.on_path(r"C:\Docs").count(), 1);
        assert_eq!(n.get(doc).unwrap().tint, Tint::Yellow);
        assert_eq!(n.get(app).unwrap().tint, Tint::Pink);
    }

    #[test]
    fn notes_follow_renames_and_round_trip() {
        let mut n = Notes::default();
        let a = n.add(Target::Document(r"C:\Docs\plan.txt".into()), "x", 1);
        let b = n.add(Target::Folder(r"C:\Docs".into()), "y", 1);
        assert!(n.renamed(r"C:\Docs", r"D:\Work"));
        assert_eq!(n.get(a).unwrap().target, Target::Document(r"D:\Work\plan.txt".into()));
        assert_eq!(n.get(b).unwrap().target, Target::Folder(r"D:\Work".into()));
        assert!(n.renamed(r"D:\Work\plan.txt", r"D:\Work\plan v2.txt"));
        assert!(n.set_text(a, "new words", 9));
        assert!(!n.set_text(a, "new words", 10));
        assert_eq!(n.get(a).unwrap().updated, 9);
        let back = Notes::parse(&n.to_toml());
        assert_eq!(back, n);
        assert!(n.remove(b).is_some());
        assert_eq!(n.notes.len(), 1);
        assert_eq!(
            Note { text: "\n  First line here that is rather long indeed\n".into(), ..n.notes[0].clone() }.headline(),
            "First line here that is rath\u{2026}"
        );
    }

    #[test]
    fn tabs_hang_from_the_top_edge() {
        let work = PxRect::new(0, 0, 1920, 1040);
        let win = PxRect::new(200, 100, 1200, 800);
        let (t0, c0) = place(win, work, 0, 1.0);
        let (t1, _) = place(win, work, 1, 1.0);
        assert_eq!(t0.right, 1200 - 150);
        assert!(t0.top < win.top && t0.bottom > win.top, "hangs over the edge");
        assert!(t1.right < t0.left);
        assert_eq!(c0.right, t0.right);
        assert!(c0.top > t0.bottom);
        // A maximised window has no room above: the tab goes inside.
        let (t, _) = place(PxRect::new(0, 0, 1920, 1040), work, 0, 1.5);
        assert!(t.top > 0);
        // Never off the screen.
        let (t, c) = place(PxRect::new(-500, 300, 100, 600), work, 3, 1.0);
        assert!(t.left >= 0 && c.left >= 0);
    }
}
