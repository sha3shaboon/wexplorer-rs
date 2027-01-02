//! Files' tools, independent of Windows (M21): batch rename with a
//! preview, image resize sizes and names, and finding duplicate files.

use std::collections::{HashMap, HashSet};

use regex::RegexBuilder;

use crate::calendar::Date;

// ---- Batch rename ----

/// Which part of a name a rename works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    /// The name without its extension.
    #[default]
    Stem,
    /// Only the extension.
    Ext,
    /// The whole name.
    Whole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    /// Each word's first letter capital.
    Title,
}

impl Case {
    pub const ALL: [Case; 4] = [Case::Keep, Case::Lower, Case::Upper, Case::Title];

    pub fn label(self) -> &'static str {
        match self {
            Case::Keep => crate::i18n::tr("Keep case"),
            Case::Lower => crate::i18n::tr("lowercase"),
            Case::Upper => crate::i18n::tr("UPPERCASE"),
            Case::Title => crate::i18n::tr("Title Case"),
        }
    }
}

/// A batch rename. `replace` may hold tokens:
/// `{name}` the old name (of the part), `{n}` a counter (`{n:3}` padded
/// to three digits), `{date}` the file's modified date (yyyy-mm-dd),
/// `{ext}` the extension.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RenameSpec {
    /// What to find; empty means the whole part.
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub match_case: bool,
    /// Only the first match in each name (else every one).
    pub first_only: bool,
    pub part: Part,
    pub case: Case,
    /// The counter's first number and step.
    pub start: i64,
    pub step: i64,
}

/// A file going into a rename.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RenameIn {
    pub name: String,
    /// Seconds since 1970.
    pub modified: u64,
    pub dir: bool,
}

/// What would happen to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It gets this name.
    Rename(String),
    /// Its name stays as it is.
    Same,
    /// The new name can't be used, and why.
    Invalid(String, &'static str),
    /// Another file has or would get this name.
    Clash(String),
}

impl Outcome {
    pub fn new_name(&self) -> Option<&str> {
        match self {
            Outcome::Rename(n) | Outcome::Invalid(n, _) | Outcome::Clash(n) => Some(n),
            Outcome::Same => None,
        }
    }

    pub fn is_problem(&self) -> bool {
        matches!(self, Outcome::Invalid(..) | Outcome::Clash(_))
    }
}

/// Split `name` into stem and extension (`"a.tar.gz"` → `"a.tar"`, `"gz"`;
/// folders and dotfiles have none).
pub fn split_name(name: &str, dir: bool) -> (&str, &str) {
    if dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = c.is_whitespace() || c == '-' || c == '_' || c == '.';
        }
    }
    out
}

fn apply_case(s: &str, c: Case) -> String {
    match c {
        Case::Keep => s.to_owned(),
        Case::Lower => s.to_lowercase(),
        Case::Upper => s.to_uppercase(),
        Case::Title => title_case(s),
    }
}

fn date_of(secs: u64) -> String {
    let d = Date::from_days_since_epoch((secs / 86_400) as i64);
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Fill in `{name}`, `{n}`, `{n:W}`, `{date}` and `{ext}`.
fn tokens(t: &str, name: &str, ext: &str, n: i64, modified: u64) -> String {
    let mut out = String::with_capacity(t.len() + name.len());
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let tok = &after[..j];
        match tok {
            "name" => out.push_str(name),
            "ext" => out.push_str(ext),
            "date" => out.push_str(&date_of(modified)),
            "n" => out.push_str(&n.to_string()),
            t if t.starts_with("n:") && t[2..].parse::<usize>().is_ok() => {
                let w: usize = t[2..].parse().unwrap_or(1).min(12);
                out.push_str(&format!("{n:0w$}"));
            }
            _ => {
                out.push('{');
                out.push_str(tok);
                out.push('}');
            }
        }
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
    "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Why Windows would refuse `name`, if it would.
pub fn invalid(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("is empty");
    }
    if name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32) {
        return Some("has a character Windows doesn't allow");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Some("ends with a dot or space");
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Some("is a name Windows keeps for itself");
    }
    if name.chars().count() > 255 {
        return Some("is too long");
    }
    None
}

/// The new name of each file, in order, with its problems. `others` are
/// the folder's other names (lowercase), which no new name may take.
/// An error in the pattern comes back as `Err`.
pub fn preview(files: &[RenameIn], spec: &RenameSpec, others: &HashSet<String>) -> Result<Vec<Outcome>, String> {
    let pattern = if spec.find.is_empty() {
        None
    } else {
        let src = if spec.regex { spec.find.clone() } else { regex::escape(&spec.find) };
        Some(RegexBuilder::new(&src).case_insensitive(!spec.match_case).size_limit(1 << 20).build().map_err(|e| e.to_string())?)
    };
    let step = if spec.step == 0 { 1 } else { spec.step };
    let mut names = Vec::with_capacity(files.len());
    for (i, f) in files.iter().enumerate() {
        let n = spec.start + step * i as i64;
        let (stem, ext) = split_name(&f.name, f.dir);
        let part = match spec.part {
            Part::Stem => stem,
            Part::Ext => ext,
            Part::Whole => f.name.as_str(),
        };
        let fill = |t: &str| tokens(t, part, ext, n, f.modified);
        let changed = match &pattern {
            None if spec.replace.is_empty() => part.to_owned(),
            None => fill(&spec.replace),
            Some(re) => {
                let rep = fill(&spec.replace);
                // `$` stays literal unless it's a regex, where $1 refers to a group.
                let rep = if spec.regex { rep } else { rep.replace('$', "$$") };
                if spec.first_only {
                    re.replace(part, rep.as_str()).into_owned()
                } else {
                    re.replace_all(part, rep.as_str()).into_owned()
                }
            }
        };
        let changed = apply_case(&changed, spec.case);
        let new = match spec.part {
            Part::Stem if ext.is_empty() => changed,
            Part::Stem => format!("{changed}.{ext}"),
            Part::Ext if changed.is_empty() => stem.to_owned(),
            Part::Ext => format!("{stem}.{changed}"),
            Part::Whole => changed,
        };
        names.push(new);
    }
    // Clashes: two new names alike, or a new name some other file has.
    let mut count: HashMap<String, usize> = HashMap::new();
    for n in &names {
        *count.entry(n.to_lowercase()).or_default() += 1;
    }
    let olds: HashSet<String> = files.iter().map(|f| f.name.to_lowercase()).collect();
    Ok(files
        .iter()
        .zip(names)
        .map(|(f, new)| {
            if new == f.name {
                return Outcome::Same;
            }
            if let Some(why) = invalid(&new) {
                return Outcome::Invalid(new, why);
            }
            let low = new.to_lowercase();
            // A case-only change of its own name is fine.
            let taken_outside = others.contains(&low) && !olds.contains(&low);
            if count.get(&low).copied().unwrap_or(0) > 1 || taken_outside {
                return Outcome::Clash(new);
            }
            Outcome::Rename(new)
        })
        .collect())
}

/// The renames to do, in an order that never overwrites: a file whose new
/// name another one still has goes by way of a temporary name. Returns
/// (from, to) steps; `tmp(i)` makes the i-th temporary name.
pub fn order(pairs: &[(String, String)], tmp: impl Fn(usize) -> String) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pending: Vec<(String, String)> = pairs.iter().filter(|(a, b)| a != b).cloned().collect();
    let mut later = Vec::new();
    let mut t = 0;
    while !pending.is_empty() {
        let holders: HashSet<String> = pending.iter().map(|(a, _)| a.to_lowercase()).collect();
        let (free, blocked): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|(a, b)| !holders.contains(&b.to_lowercase()) || a.eq_ignore_ascii_case(b));
        if free.is_empty() {
            // A cycle (a→b, b→a): move one aside to break it.
            let mut blocked = blocked;
            let (a, b) = blocked.remove(0);
            let tmpname = tmp(t);
            t += 1;
            out.push((a, tmpname.clone()));
            later.push((tmpname, b));
            pending = blocked;
            continue;
        }
        out.extend(free);
        pending = blocked;
    }
    out.extend(later);
    out
}

// ---- Image resize ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
    Phone,
    Custom(u32, u32),
    /// This percent of the picture's own size (100: the same size, for a
    /// change of format only).
    Scale(u32),
}

impl Size {
    pub const PRESETS: [Size; 4] = [Size::Small, Size::Medium, Size::Large, Size::Phone];

    pub fn box_px(self) -> (u32, u32) {
        match self {
            Size::Small => (854, 480),
            Size::Medium => (1366, 768),
            Size::Large => (1920, 1080),
            Size::Phone => (320, 568),
            Size::Custom(w, h) => (w, h),
            Size::Scale(_) => (0, 0),
        }
    }

    pub fn label(self) -> String {
        let (w, h) = self.box_px();
        match self {
            Size::Small => format!("Small ({w} \u{d7} {h})"),
            Size::Medium => format!("Medium ({w} \u{d7} {h})"),
            Size::Large => format!("Large ({w} \u{d7} {h})"),
            Size::Phone => format!("Phone ({w} \u{d7} {h})"),
            Size::Custom(..) => format!("Custom ({w} \u{d7} {h})"),
            Size::Scale(p) => format!("{p}%"),
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Size::Small => "Small",
            Size::Medium => "Medium",
            Size::Large => "Large",
            Size::Phone => "Phone",
            Size::Custom(..) => "Resized",
            Size::Scale(50) => "50%",
            Size::Scale(100) => "",
            Size::Scale(_) => "Scaled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// Inside the box, keeping its shape.
    #[default]
    Fit,
    /// Covering the box, keeping its shape, cut to it.
    Fill,
    /// Exactly the box.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Keep,
    Jpeg,
    Png,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeSpec {
    pub size: Size,
    pub fit: Fit,
    /// Leave smaller pictures as they are.
    pub shrink_only: bool,
    pub format: Format,
    /// Replace the originals instead of making copies.
    pub in_place: bool,
}

impl Default for ResizeSpec {
    fn default() -> Self {
        ResizeSpec { size: Size::Medium, fit: Fit::Fit, shrink_only: true, format: Format::Keep, in_place: false }
    }
}

/// The size a `w`×`h` picture is scaled to, and the part of the scaled
/// picture kept (x, y, w, h) when Fill cuts it. None: leave it be.
/// The scaled size, and the part of it kept (x, y, w, h).
pub type Target = ((u32, u32), (u32, u32, u32, u32));

pub fn target(w: u32, h: u32, spec: &ResizeSpec) -> Option<Target> {
    if w == 0 || h == 0 {
        return None;
    }
    if let Size::Scale(p) = spec.size {
        let tw = ((w as u64 * p as u64 + 50) / 100).max(1) as u32;
        let th = ((h as u64 * p as u64 + 50) / 100).max(1) as u32;
        // The same size is still worth writing in another format.
        if (tw, th) == (w, h) && spec.format == Format::Keep {
            return None;
        }
        return Some(((tw, th), (0, 0, tw, th)));
    }
    let (bw, bh) = spec.size.box_px();
    if bw == 0 || bh == 0 {
        return None;
    }
    let (sx, sy) = (bw as f64 / w as f64, bh as f64 / h as f64);
    let (tw, th) = match spec.fit {
        Fit::Stretch => (bw, bh),
        Fit::Fit => {
            let s = sx.min(sy);
            (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
        }
        Fit::Fill => {
            let s = sx.max(sy);
            (((w as f64 * s).round() as u32).max(bw), ((h as f64 * s).round() as u32).max(bh))
        }
    };
    if spec.shrink_only && tw >= w && th >= h {
        return None;
    }
    let crop = match spec.fit {
        Fit::Fill => ((tw - bw) / 2, (th - bh) / 2, bw, bh),
        _ => (0, 0, tw, th),
    };
    if (tw, th) == (w, h) && crop == (0, 0, w, h) {
        return None;
    }
    Some(((tw, th), crop))
}

/// The resized copy's name: `photo (Medium).jpg`; in place, the same name
/// (with the new extension when the format changes).
pub fn resized_name(name: &str, spec: &ResizeSpec) -> String {
    let (stem, ext) = split_name(name, false);
    let ext = match spec.format {
        Format::Keep => ext.to_owned(),
        Format::Jpeg => "jpg".into(),
        Format::Png => "png".into(),
    };
    let tag = spec.size.tag();
    let stem = if spec.in_place || tag.is_empty() { stem.to_owned() } else { format!("{stem} ({tag})") };
    if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    }
}

/// Whether the resizer reads this kind of file.
pub fn resizable(name: &str) -> bool {
    let (_, ext) = split_name(name, false);
    ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "heic"].iter().any(|e| e.eq_ignore_ascii_case(ext))
}

// ---- Duplicates ----

/// Files that could be alike: two or more of the same size (empty files
/// left out). Each group lists indices into `sizes`, biggest groups of
/// bytes first.
pub fn same_size(sizes: &[u64]) -> Vec<Vec<usize>> {
    let mut by: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, &s) in sizes.iter().enumerate() {
        if s > 0 {
            by.entry(s).or_default().push(i);
        }
    }
    let mut out: Vec<(u64, Vec<usize>)> = by.into_iter().filter(|(_, v)| v.len() > 1).collect();
    out.sort_by(|a, b| (b.0 * b.1.len() as u64).cmp(&(a.0 * a.1.len() as u64)).then(a.1[0].cmp(&b.1[0])));
    out.into_iter().map(|(_, v)| v).collect()
}

/// Split a same-size group by content hash: groups of two or more alike.
pub fn same_content<H: Eq + std::hash::Hash + Clone>(group: &[usize], hash: impl Fn(usize) -> Option<H>) -> Vec<Vec<usize>> {
    let mut by: HashMap<H, Vec<usize>> = HashMap::new();
    let mut order = Vec::new();
    for &i in group {
        if let Some(h) = hash(i) {
            let e = by.entry(h.clone()).or_default();
            if e.is_empty() {
                order.push(h);
            }
            e.push(i);
        }
    }
    order.into_iter().filter_map(|h| by.remove(&h)).filter(|v| v.len() > 1).collect()
}

/// A duplicate as the review shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Dup {
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

/// Which file of a group to keep by default: the oldest, then the one
/// with the shortest path.
pub fn keeper(group: &[Dup]) -> usize {
    (0..group.len()).min_by_key(|&i| (group[i].modified, group[i].path.len(), group[i].path.clone())).unwrap_or(0)
}

/// The bytes freed by deleting all but one of each group.
pub fn wasted(groups: &[Vec<Dup>]) -> u64 {
    groups.iter().map(|g| g.first().map(|d| d.size * (g.len() as u64).saturating_sub(1)).unwrap_or(0)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_pictures() {
        let half = ResizeSpec { size: Size::Scale(50), shrink_only: false, ..Default::default() };
        assert_eq!(target(1001, 600, &half), Some(((501, 300), (0, 0, 501, 300))));
        assert_eq!(resized_name("photo.jpg", &half), "photo (50%).jpg");
        let png = ResizeSpec { size: Size::Scale(100), format: Format::Png, shrink_only: false, ..Default::default() };
        assert_eq!(target(640, 480, &png), Some(((640, 480), (0, 0, 640, 480))));
        assert_eq!(resized_name("photo.jpg", &png), "photo.png");
        let same = ResizeSpec { size: Size::Scale(100), ..Default::default() };
        assert_eq!(target(640, 480, &same), None);
    }

    fn files(names: &[&str]) -> Vec<RenameIn> {
        names.iter().map(|n| RenameIn { name: n.to_string(), modified: 1_700_000_000, dir: false }).collect()
    }

    #[test]
    fn find_and_replace_with_numbers_dates_and_case() {
        let f = files(&["IMG_0001.JPG", "IMG_0002.JPG", "notes.txt"]);
        let none = HashSet::new();
        let spec = RenameSpec { find: "img_".into(), replace: "Trip ".into(), ..Default::default() };
        let out = preview(&f, &spec, &none).unwrap();
        assert_eq!(out[0], Outcome::Rename("Trip 0001.JPG".into()));
        assert_eq!(out[2], Outcome::Same, "nothing matched");

        let spec = RenameSpec { replace: "Holiday {n:3}".into(), start: 1, step: 1, ..Default::default() };
        let out = preview(&f, &spec, &none).unwrap();
        assert_eq!(out[1], Outcome::Rename("Holiday 002.JPG".into()));

        let spec = RenameSpec { replace: "{date} {name}".into(), case: Case::Lower, ..Default::default() };
        assert_eq!(preview(&f[..1], &spec, &none).unwrap()[0], Outcome::Rename("2023-11-14 img_0001.JPG".into()));

        let spec = RenameSpec { part: Part::Ext, case: Case::Lower, ..Default::default() };
        assert_eq!(preview(&f[..1], &spec, &none).unwrap()[0], Outcome::Rename("IMG_0001.jpg".into()));

        let spec = RenameSpec { find: r"(\w+)_(\d+)".into(), replace: "$2-$1".into(), regex: true, ..Default::default() };
        assert_eq!(preview(&f[..1], &spec, &none).unwrap()[0], Outcome::Rename("0001-IMG.JPG".into()));

        let spec = RenameSpec { find: "0".into(), replace: "$".into(), first_only: true, match_case: true, ..Default::default() };
        assert_eq!(preview(&f[..1], &spec, &none).unwrap()[0], Outcome::Rename("IMG_$001.JPG".into()), "a $ stays a $");

        assert_eq!(apply_case("the quick-brown fox", Case::Title), "The Quick-Brown Fox");
        assert!(preview(&f, &RenameSpec { find: "(".into(), regex: true, ..Default::default() }, &none).is_err());
        assert_eq!(tokens("{x} {n", "a", "", 1, 0), "{x} {n");
    }

    #[test]
    fn clashes_and_bad_names_are_caught() {
        let f = files(&["a.txt", "b.txt", "c.txt"]);
        let others: HashSet<String> = ["taken.txt".to_string()].into();
        let same = RenameSpec { replace: "same".into(), ..Default::default() };
        let out = preview(&f, &same, &others).unwrap();
        assert!(out.iter().all(|o| matches!(o, Outcome::Clash(_))));
        let out = preview(&f[..1], &RenameSpec { replace: "taken".into(), ..Default::default() }, &others).unwrap();
        assert_eq!(out[0], Outcome::Clash("taken.txt".into()));
        let out = preview(&f[..1], &RenameSpec { replace: "a:b".into(), ..Default::default() }, &others).unwrap();
        assert!(matches!(out[0], Outcome::Invalid(_, _)));
        assert_eq!(invalid("CON.txt"), Some("is a name Windows keeps for itself"));
        assert_eq!(invalid("ok. "), Some("ends with a dot or space"));
        assert_eq!(invalid("fine.txt"), None);
        // Swapping names within the batch is not a clash.
        let swap = files(&["1.txt", "2.txt"]);
        let rev = RenameSpec { replace: "{n}".into(), start: 2, step: -1, ..Default::default() };
        let out = preview(&swap, &rev, &["1.txt".into(), "2.txt".into()].into()).unwrap();
        assert_eq!(out, [Outcome::Rename("2.txt".into()), Outcome::Rename("1.txt".into())]);
        // Case-only change of its own name.
        let out = preview(&f[..1], &RenameSpec { case: Case::Upper, ..Default::default() }, &["a.txt".into()].into()).unwrap();
        assert_eq!(out[0], Outcome::Rename("A.txt".into()));
        assert_eq!(split_name(".gitignore", false), (".gitignore", ""));
        assert_eq!(split_name("a.tar.gz", false), ("a.tar", "gz"));
        assert_eq!(split_name("dir.d", true), ("dir.d", ""));
    }

    #[test]
    fn renames_run_in_an_order_that_never_overwrites() {
        let p = |a: &str, b: &str| (a.to_string(), b.to_string());
        let steps = order(&[p("1", "2"), p("2", "1")], |i| format!("~tmp{i}"));
        assert_eq!(steps, [p("1", "~tmp0"), p("2", "1"), p("~tmp0", "2")]);
        let chain = order(&[p("a", "b"), p("b", "c")], |i| format!("~{i}"));
        assert_eq!(chain, [p("b", "c"), p("a", "b")], "b moves out of the way first");
        // Simulate: every step's target is free when it runs.
        let mut have: HashSet<String> = ["1", "2", "3"].iter().map(|s| s.to_string()).collect();
        for (a, b) in order(&[p("1", "2"), p("2", "3"), p("3", "1")], |i| format!("~{i}")) {
            assert!(have.remove(&a) && !have.contains(&b), "{a} → {b}");
            have.insert(b);
        }
        assert_eq!(order(&[p("A", "a")], |_| String::new()), [p("A", "a")], "a case-only change runs directly");
    }

    #[test]
    fn resize_sizes_and_names() {
        let s = ResizeSpec::default();
        assert_eq!(target(4000, 3000, &s), Some(((1024, 768), (0, 0, 1024, 768))));
        assert_eq!(target(800, 600, &s), None, "smaller pictures are left alone");
        let grow = ResizeSpec { shrink_only: false, ..s };
        assert_eq!(target(800, 600, &grow).unwrap().0, (1024, 768));
        let fill = ResizeSpec { fit: Fit::Fill, ..s };
        let ((w, h), crop) = target(4000, 3000, &fill).unwrap();
        assert_eq!((w, h), (1366, 1025));
        assert_eq!(crop, (0, 128, 1366, 768));
        let stretch = ResizeSpec { fit: Fit::Stretch, size: Size::Custom(100, 50), ..s };
        assert_eq!(target(400, 400, &stretch).unwrap().0, (100, 50));
        assert_eq!(resized_name("beach.jpeg", &s), "beach (Medium).jpeg");
        assert_eq!(resized_name("beach.png", &ResizeSpec { format: Format::Jpeg, in_place: true, ..s }), "beach.jpg");
        assert!(resizable("A.HEIC") && !resizable("notes.txt"));
        assert_eq!(Size::Phone.label(), "Phone (320 \u{d7} 568)");
    }

    #[test]
    fn duplicates_by_size_then_content() {
        let sizes = [10, 0, 10, 5, 10, 0, 5, 7];
        let groups = same_size(&sizes);
        assert_eq!(groups, [vec![0, 2, 4], vec![3, 6]]);
        let hashes = ["x", "", "y", "z", "x", "", "z", ""];
        let alike = same_content(&groups[0], |i| Some(hashes[i]));
        assert_eq!(alike, [vec![0, 4]]);
        assert!(same_content(&groups[0], |_| None::<u8>).is_empty());
        let d = |p: &str, m: u64| Dup { path: p.into(), size: 100, modified: m };
        let g = vec![d(r"C:\b\copy.txt", 5), d(r"C:\a.txt", 5), d(r"C:\c.txt", 9)];
        assert_eq!(keeper(&g), 1);
        assert_eq!(wasted(&[g, vec![d("x", 1), d("y", 1)]]), 300);
    }
}
