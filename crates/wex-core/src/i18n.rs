//! Translations (M27).
//!
//! Every string a person reads goes through [`tr`] (or [`tr_fmt`] when it
//! has values in it), keyed by its English text. Strings that live in
//! constant tables are marked with [`tx`], which changes nothing but lets
//! the completeness test find them; the code that shows them calls `tr`.
//!
//! Each language's table is built in (`lang/<code>.toml`). The person can
//! fix or add strings without a rebuild in `translations.toml` in the
//! config folder, one table per language code:
//!
//! ```toml
//! [fr]
//! "Settings" = "Réglages"
//! ```
//!
//! A pseudo-language (`qps-ploc`) accents every letter, adds a third to
//! the length and brackets each string: text drawn without the brackets
//! was never translated, and text cut short shows a missing bracket.
//!
//! Dates, times, numbers and sizes follow Windows' regional format, not
//! the language (see the shell's clock and the Files columns).

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    En,
    Ar,
    Es,
    Fr,
    De,
    ZhHans,
    Ja,
    Pt,
    /// The test language: accented, longer, bracketed English.
    Pseudo,
}

impl Lang {
    /// The languages a person can choose.
    pub const ALL: [Lang; 8] = [Lang::En, Lang::Ar, Lang::Es, Lang::Fr, Lang::De, Lang::ZhHans, Lang::Ja, Lang::Pt];
    /// The languages with a table of their own.
    pub const TRANSLATED: [Lang; 7] = [Lang::Ar, Lang::Es, Lang::Fr, Lang::De, Lang::ZhHans, Lang::Ja, Lang::Pt];

    /// Its code: the table's file name and the `language` setting.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ar => "ar",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::ZhHans => "zh-Hans",
            Lang::Ja => "ja",
            Lang::Pt => "pt",
            Lang::Pseudo => "qps-ploc",
        }
    }

    /// Its name in itself, for the language list.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ar => "العربية",
            Lang::Es => "Español",
            Lang::Fr => "Français",
            Lang::De => "Deutsch",
            Lang::ZhHans => "简体中文",
            Lang::Ja => "日本語",
            Lang::Pt => "Português",
            Lang::Pseudo => "Pseudo",
        }
    }

    /// Written right to left: every surface mirrors.
    pub fn rtl(self) -> bool {
        self == Lang::Ar
    }

    /// The language a BCP 47 tag ("fr-CA", "zh-Hans-CN", "zh-CN", "pt-BR")
    /// asks for, if there is a table for it. Traditional Chinese has none.
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let t = tag.trim().replace('_', "-").to_ascii_lowercase();
        if t.is_empty() {
            return None;
        }
        if t == "qps-ploc" || t == "pseudo" {
            return Some(Lang::Pseudo);
        }
        let mut parts = t.split('-');
        let main = parts.next().unwrap_or_default();
        let rest: Vec<&str> = parts.collect();
        Some(match main {
            "en" => Lang::En,
            "ar" => Lang::Ar,
            "es" => Lang::Es,
            "fr" => Lang::Fr,
            "de" => Lang::De,
            "ja" => Lang::Ja,
            "pt" => Lang::Pt,
            "zh" => {
                let traditional = rest.iter().any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo"));
                let simplified = rest.is_empty() || rest.iter().any(|p| matches!(*p, "hans" | "cn" | "sg" | "my"));
                if traditional || !simplified {
                    return None;
                }
                Lang::ZhHans
            }
            _ => return None,
        })
    }

    /// The first of Windows' preferred display languages that has a table,
    /// else English.
    pub fn from_preferred<S: AsRef<str>>(tags: &[S]) -> Lang {
        tags.iter().find_map(|t| Lang::from_tag(t.as_ref())).unwrap_or(Lang::En)
    }

    /// The language to show: the `language` setting ("auto", or a code),
    /// else Windows' preferred languages.
    pub fn resolve<S: AsRef<str>>(setting: &str, windows: &[S]) -> Lang {
        let s = setting.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("auto") {
            return Lang::from_preferred(windows);
        }
        Lang::from_tag(s).unwrap_or_else(|| Lang::from_preferred(windows))
    }

    fn index(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Ar => 1,
            Lang::Es => 2,
            Lang::Fr => 3,
            Lang::De => 4,
            Lang::ZhHans => 5,
            Lang::Ja => 6,
            Lang::Pt => 7,
            Lang::Pseudo => 8,
        }
    }

    fn from_index(i: u8) -> Lang {
        match i {
            1 => Lang::Ar,
            2 => Lang::Es,
            3 => Lang::Fr,
            4 => Lang::De,
            5 => Lang::ZhHans,
            6 => Lang::Ja,
            7 => Lang::Pt,
            8 => Lang::Pseudo,
            _ => Lang::En,
        }
    }

    /// The built-in table's text.
    pub fn builtin(self) -> &'static str {
        match self {
            Lang::Ar => include_str!("../lang/ar.toml"),
            Lang::Es => include_str!("../lang/es.toml"),
            Lang::Fr => include_str!("../lang/fr.toml"),
            Lang::De => include_str!("../lang/de.toml"),
            Lang::ZhHans => include_str!("../lang/zh-Hans.toml"),
            Lang::Ja => include_str!("../lang/ja.toml"),
            Lang::Pt => include_str!("../lang/pt.toml"),
            Lang::En | Lang::Pseudo => "",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The language strings are shown in.
pub fn lang() -> Lang {
    Lang::from_index(CURRENT.load(Ordering::Relaxed))
}

/// Show strings in `l` from now on. Windows lay themselves out again to
/// pick it up (the shell does this when the setting or Windows changes).
pub fn set_lang(l: Lang) {
    CURRENT.store(l.index(), Ordering::Relaxed);
}

type Table = HashMap<&'static str, &'static str>;

/// Parse a table: `"English" = "translation"` lines (TOML). A malformed
/// file gives an empty table and the error.
pub fn parse_table(text: &str) -> Result<HashMap<String, String>, String> {
    let v: toml::Table = text.parse().map_err(|e: toml::de::Error| e.message().to_owned())?;
    Ok(v.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned()))).collect())
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn builtin_table(l: Lang) -> &'static Table {
    static TABLES: [OnceLock<Table>; 9] = [const { OnceLock::new() }; 9];
    TABLES[l.index() as usize]
        .get_or_init(|| parse_table(l.builtin()).unwrap_or_default().into_iter().map(|(k, v)| (leak(k), leak(v))).collect())
}

/// The person's own fixes, per language code (`translations.toml`).
static OVERRIDES: RwLock<Option<HashMap<Lang, Table>>> = RwLock::new(None);

/// Load the person's `translations.toml` (text of the whole file): one
/// table per language code. Returns what was wrong with it, if anything;
/// the parts that could be read are used.
pub fn load_overrides(text: &str) -> Result<usize, String> {
    let v: toml::Table = text.parse().map_err(|e: toml::de::Error| e.message().to_owned())?;
    let mut all: HashMap<Lang, Table> = HashMap::new();
    let mut n = 0;
    let mut unknown = Vec::new();
    for (code, t) in v {
        let Some(l) = Lang::from_tag(&code) else {
            unknown.push(code);
            continue;
        };
        let Some(t) = t.as_table() else { continue };
        let table = all.entry(l).or_default();
        for (k, v) in t {
            if let Some(s) = v.as_str() {
                table.insert(leak(k.clone()), leak(s.to_owned()));
                n += 1;
            }
        }
    }
    if let Ok(mut o) = OVERRIDES.write() {
        *o = Some(all);
    }
    if unknown.is_empty() {
        Ok(n)
    } else {
        Err(format!("no such language: {}", unknown.join(", ")))
    }
}

fn overridden(l: Lang, s: &str) -> Option<&'static str> {
    let o = OVERRIDES.read().ok()?;
    o.as_ref()?.get(&l)?.get(s).copied()
}

/// `s` (English) in the current language.
pub fn tr(s: &'static str) -> &'static str {
    tr_in(lang(), s)
}

/// `s` (English) in `l`.
pub fn tr_in(l: Lang, s: &'static str) -> &'static str {
    if let Some(t) = overridden(l, s) {
        return t;
    }
    match l {
        Lang::En => s,
        Lang::Pseudo => pseudo_cached(s),
        _ => builtin_table(l).get(s).copied().unwrap_or(s),
    }
}

/// `pattern` (English, with `{name}` placeholders) in the current language,
/// with the values put in.
pub fn tr_fmt(pattern: &'static str, args: &[(&str, &dyn Display)]) -> String {
    fill(tr(pattern), args)
}

/// Put `args` into `{name}` placeholders.
pub fn fill(pattern: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = pattern.to_owned();
    for (name, v) in args {
        let key = format!("{{{name}}}");
        if out.contains(&key) {
            out = out.replace(&key, &v.to_string());
        }
    }
    out
}

/// Mark a string in a constant table as one to translate. It changes
/// nothing: the code that shows the string calls [`tr`].
pub const fn tx(s: &'static str) -> &'static str {
    s
}

/// Short month names, January first, in the display language. Code that
/// can ask Windows for the regional format does that instead.
pub fn month_short(month: u32) -> &'static str {
    const M: [&str; 12] = [
        tx("Jan"),
        tx("Feb"),
        tx("Mar"),
        tx("Apr"),
        tx("May"),
        tx("Jun"),
        tx("Jul"),
        tx("Aug"),
        tx("Sep"),
        tx("Oct"),
        tx("Nov"),
        tx("Dec"),
    ];
    tr(M[(month.clamp(1, 12) - 1) as usize])
}

/// Short weekday names, Monday first (0), in the display language.
pub fn weekday_short(day: usize) -> &'static str {
    const D: [&str; 7] = [tx("Mon"), tx("Tue"), tx("Wed"), tx("Thu"), tx("Fri"), tx("Sat"), tx("Sun")];
    tr(D[day.min(6)])
}

/// The `{name}` placeholders in a string, sorted.
pub fn placeholders(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        let after = &rest[a + 1..];
        let Some(b) = after.find('}') else { break };
        let name = &after[..b];
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push(name.to_owned());
        }
        rest = &after[b + 1..];
    }
    out.sort();
    out
}

/// The brackets around every pseudo-language string.
pub const PSEUDO_OPEN: char = '⟦';
pub const PSEUDO_CLOSE: char = '⟧';

/// `s` in the pseudo-language: letters accented, a third longer, bracketed.
/// `{name}` placeholders are kept.
pub fn pseudo(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2 + 8);
    out.push(PSEUDO_OPEN);
    let mut in_placeholder = false;
    let mut letters = 0usize;
    for c in s.chars() {
        if c == '{' {
            in_placeholder = true;
        }
        if in_placeholder {
            out.push(c);
            if c == '}' {
                in_placeholder = false;
            }
            continue;
        }
        if c.is_ascii_alphabetic() {
            letters += 1;
        }
        out.push(accent(c));
    }
    // A third longer, as German and French often are.
    for _ in 0..letters.div_ceil(3) {
        out.push('·');
    }
    out.push(PSEUDO_CLOSE);
    out
}

fn accent(c: char) -> char {
    match c {
        'a' => 'á',
        'b' => 'ƀ',
        'c' => 'ç',
        'd' => 'ð',
        'e' => 'é',
        'f' => 'ƒ',
        'g' => 'ĝ',
        'h' => 'ĥ',
        'i' => 'î',
        'j' => 'ĵ',
        'k' => 'ķ',
        'l' => 'ļ',
        'm' => 'ɱ',
        'n' => 'ñ',
        'o' => 'ö',
        'p' => 'þ',
        'q' => 'ǫ',
        'r' => 'ŕ',
        's' => 'š',
        't' => 'ţ',
        'u' => 'û',
        'v' => 'ṽ',
        'w' => 'ŵ',
        'x' => 'ẋ',
        'y' => 'ý',
        'z' => 'ž',
        'A' => 'Å',
        'B' => 'Ɓ',
        'C' => 'Ç',
        'D' => 'Ð',
        'E' => 'É',
        'F' => 'Ƒ',
        'G' => 'Ĝ',
        'H' => 'Ĥ',
        'I' => 'Î',
        'J' => 'Ĵ',
        'K' => 'Ķ',
        'L' => 'Ļ',
        'M' => 'Ṁ',
        'N' => 'Ñ',
        'O' => 'Ö',
        'P' => 'Þ',
        'Q' => 'Ǫ',
        'R' => 'Ŕ',
        'S' => 'Š',
        'T' => 'Ţ',
        'U' => 'Û',
        'V' => 'Ṽ',
        'W' => 'Ŵ',
        'X' => 'Ẋ',
        'Y' => 'Ý',
        'Z' => 'Ž',
        other => other,
    }
}

fn pseudo_cached(s: &'static str) -> &'static str {
    static CACHE: Mutex<Option<HashMap<&'static str, &'static str>>> = Mutex::new(None);
    let Ok(mut c) = CACHE.lock() else { return s };
    c.get_or_insert_with(HashMap::new).entry(s).or_insert_with(|| leak(pseudo(s)))
}

/// Runs of plain ASCII letters in drawn text that sit outside pseudo
/// brackets: English that never went through [`tr`]. Words of one or two
/// letters are left out (units, drive letters).
pub fn untranslated_runs(drawn: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<String>| {
        if word.chars().count() >= 3 {
            out.push(std::mem::take(word));
        } else {
            word.clear();
        }
    };
    for c in drawn.chars() {
        match c {
            PSEUDO_OPEN => {
                flush(&mut word, &mut out);
                depth += 1;
            }
            PSEUDO_CLOSE => {
                depth = (depth - 1).max(0);
            }
            c if depth == 0 && c.is_ascii_alphabetic() => word.push(c),
            _ => flush(&mut word, &mut out),
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The strings marked for translation in Rust source: the literal first
/// argument of `tr(`, `tr_in(…, `, `tr_fmt(` and `tx(`.
pub fn extract_keys(source: &str) -> Vec<String> {
    let re = regex::Regex::new(r#"\b(?:tr|tr_fmt|tx)\(\s*"((?:[^"\\]|\\.)*)""#).expect("pattern");
    let re_in = regex::Regex::new(r#"\btr_in\([^,()]+,\s*"((?:[^"\\]|\\.)*)""#).expect("pattern");
    re.captures_iter(source).chain(re_in.captures_iter(source)).map(|c| unescape(&c[1])).collect()
}

/// A Rust string literal's text, for the escapes UI strings use.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('\\') => out.push('\\'),
            Some('u') => {
                let mut hex = String::new();
                if it.peek() == Some(&'{') {
                    it.next();
                    for h in it.by_ref() {
                        if h == '}' {
                            break;
                        }
                        hex.push(h);
                    }
                }
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Previous, play, next (or any row of transport controls laid out from
/// the start edge), in the order to lay them out on a surface that is
/// mirrored for a right-to-left language: media controls stay left to
/// right there, the way media apps keep them, so the first and the last
/// trade places (the mirror then puts them back where they were).
pub fn transport_order<T>(mut row: [T; 3], mirrored: bool) -> [T; 3] {
    if mirrored {
        row.swap(0, 2);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn tags_pick_tables() {
        assert_eq!(Lang::from_tag("fr-CA"), Some(Lang::Fr));
        assert_eq!(Lang::from_tag("pt-BR"), Some(Lang::Pt));
        assert_eq!(Lang::from_tag("zh-Hans-CN"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_tag("zh-CN"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_tag("zh-TW"), None);
        assert_eq!(Lang::from_tag("zh-Hant"), None);
        assert_eq!(Lang::from_tag("ar-SA"), Some(Lang::Ar));
        assert_eq!(Lang::from_tag("nl-NL"), None);
        assert_eq!(Lang::from_preferred(&["nl-NL", "de-DE", "en-US"]), Lang::De);
        assert_eq!(Lang::from_preferred(&["nl-NL"]), Lang::En);
        assert_eq!(Lang::resolve("auto", &["ja-JP"]), Lang::Ja);
        assert_eq!(Lang::resolve("es", &["ja-JP"]), Lang::Es);
        assert_eq!(Lang::resolve("klingon", &["ja-JP"]), Lang::Ja);
        assert!(Lang::Ar.rtl() && !Lang::Fr.rtl());
    }

    #[test]
    fn pseudo_keeps_placeholders_and_grows() {
        let p = pseudo("Open {name} now");
        assert!(p.starts_with(PSEUDO_OPEN) && p.ends_with(PSEUDO_CLOSE));
        assert!(p.contains("{name}"));
        assert!(p.chars().count() > "Open {name} now".chars().count() + 3);
        assert!(untranslated_runs(&p).is_empty());
        assert_eq!(untranslated_runs("Ok then ⟦Ŝéţ⟧ Settings"), vec!["then", "Settings"]);
    }

    #[test]
    fn fill_and_placeholders() {
        assert_eq!(fill("{n} of {total}", &[("n", &3), ("total", &10)]), "3 of 10");
        assert_eq!(placeholders("{b} and {a}, not {} or {x y}"), vec!["a", "b"]);
    }

    #[test]
    fn keys_are_found_in_source() {
        let src = r#"let a = tr("Open"); let b = tr_fmt("{n} items", &[]); const C: &str = tx("Say \"hi\"");
            let d = i18n::tr_in(Lang::Fr, "Close"); let e = attr("no"); let f = tr( "Multi\nline" );"#;
        let keys: BTreeSet<String> = extract_keys(src).into_iter().collect();
        let want: BTreeSet<String> = ["Open", "{n} items", "Say \"hi\"", "Close", "Multi\nline"].iter().map(|s| s.to_string()).collect();
        assert_eq!(keys, want);
    }

    #[test]
    fn overrides_win_over_tables() {
        let _ = load_overrides("[fr]\n\"Zebra crossing\" = \"Passage piéton\"\n");
        assert_eq!(tr_in(Lang::Fr, "Zebra crossing"), "Passage piéton");
        assert_eq!(tr_in(Lang::De, "Zebra crossing"), "Zebra crossing");
        assert!(load_overrides("[xx]\n\"a\" = \"b\"\n").is_err());
        let _ = load_overrides("");
    }

    fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "target") {
                    sources(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                if let Ok(t) = std::fs::read_to_string(&p) {
                    out.push((p.display().to_string(), t));
                }
            }
        }
    }

    /// Every string to translate: marked in the source, or shown from a
    /// model's tables.
    fn all_keys() -> BTreeSet<String> {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        sources(&crates, &mut files);
        let mut keys = BTreeSet::new();
        for (path, text) in &files {
            if path.ends_with("i18n.rs") {
                continue; // Its examples are not strings to show.
            }
            keys.extend(extract_keys(text));
        }
        keys.extend(crate::settings::strings().into_iter().map(str::to_owned));
        keys.extend(crate::settings::SEEDS.iter().map(|s| s.0.to_owned()));
        keys
    }

    /// `I18N_DUMP=<dir> cargo test -p wex-core dump_missing -- --ignored`
    /// writes each language's missing strings to `<dir>/<code>.txt`, one
    /// per line (as JSON strings), for drafting.
    #[test]
    #[ignore]
    fn dump_missing() {
        let Ok(dir) = std::env::var("I18N_DUMP") else { return };
        let keys = all_keys();
        for l in Lang::TRANSLATED {
            let table = parse_table(l.builtin()).unwrap_or_default();
            let missing: Vec<String> =
                keys.iter().filter(|k| !table.contains_key(*k)).map(|k| serde_json::to_string(k).unwrap_or_default()).collect();
            let _ = std::fs::write(Path::new(&dir).join(format!("{}.txt", l.code())), missing.join("\n"));
        }
    }

    /// Every string marked in any crate has a translation in every
    /// language, with the same placeholders, and no table keeps strings
    /// the code no longer uses.
    #[test]
    fn every_language_is_complete() {
        let keys = all_keys();
        let mut problems = Vec::new();
        for l in Lang::TRANSLATED {
            let table = match parse_table(l.builtin()) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(format!("{}: unreadable: {e}", l.code()));
                    continue;
                }
            };
            let missing: Vec<&String> = keys.iter().filter(|k| !table.contains_key(*k)).collect();
            let stale: Vec<&String> = table.keys().filter(|k| !keys.contains(*k)).collect();
            let bad: Vec<&String> = table.iter().filter(|(k, v)| placeholders(k) != placeholders(v)).map(|(k, _)| k).collect();
            for k in missing.iter().take(20) {
                problems.push(format!("{}: missing {k:?}", l.code()));
            }
            if missing.len() > 20 {
                problems.push(format!("{}: and {} more missing", l.code(), missing.len() - 20));
            }
            for k in stale {
                problems.push(format!("{}: not used any more: {k:?}", l.code()));
            }
            for k in bad {
                problems.push(format!("{}: placeholders differ in {k:?}", l.code()));
            }
        }
        assert!(problems.is_empty(), "{} strings marked; problems:\n{}", keys.len(), problems.join("\n"));
    }

    #[test]
    fn transport_controls_stay_left_to_right() {
        assert_eq!(super::transport_order(["prev", "play", "next"], false), ["prev", "play", "next"]);
        assert_eq!(super::transport_order(["prev", "play", "next"], true), ["next", "play", "prev"]);
    }
}
