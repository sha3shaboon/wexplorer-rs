//! Instant search over a few thousand names (apps, settings pages, commands).
//!
//! Matching is case- and accent-insensitive and ranks, best first: the whole
//! name, a prefix of the name, a prefix of a word (`"code"` finds "Visual
//! Studio Code"), the initials (`"vsc"`), a substring, and finally the
//! letters in order (`"ntpd"` finds "Notepad").

/// Fold case and common Latin accents so "é" matches "e".
pub fn normalize(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'č' | 'ć' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ß' => 's',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            'ł' => 'l',
            'ř' => 'r',
            c => c,
        })
        .collect()
}

/// The words of a name: split on anything that is not a letter or digit, and
/// on lower-to-upper case changes ("PowerShell" -> "power", "shell").
pub fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(normalize(&cur));
                cur.clear();
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(normalize(&cur));
            cur.clear();
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(normalize(&cur));
    }
    out
}

pub const EXACT: i32 = 1000;
pub const PREFIX: i32 = 900;
pub const WORD_PREFIX: i32 = 800;
pub const INITIALS: i32 = 700;
pub const SUBSTRING: i32 = 600;
pub const SUBSEQUENCE: i32 = 300;

/// How well `query` matches `name`; `None` if it does not match at all.
pub fn score(query: &str, name: &str) -> Option<i32> {
    let q = normalize(query.trim());
    if q.is_empty() {
        return None;
    }
    let n = normalize(name);
    if n == q {
        return Some(EXACT);
    }
    if n.starts_with(&q) {
        // Closer in length is better: "note" ranks "Notes" above "Notepad++ Portable".
        return Some(PREFIX + (q.chars().count() * 50 / n.chars().count().max(1)) as i32);
    }
    let ws = words(name);
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.len() > 1 {
        if tokens.iter().all(|t| ws.iter().any(|w| w.starts_with(t))) {
            return Some(WORD_PREFIX);
        }
        if tokens.iter().all(|t| n.contains(t)) {
            return Some(SUBSTRING);
        }
        return None;
    }
    if let Some(i) = ws.iter().position(|w| w.starts_with(&q)) {
        return Some(WORD_PREFIX - (i as i32 * 5).min(50));
    }
    if q.chars().count() >= 2 {
        let initials: String = ws.iter().filter_map(|w| w.chars().next()).collect();
        if initials.starts_with(&q) {
            return Some(INITIALS);
        }
    }
    if let Some(pos) = n.find(&q) {
        return Some(SUBSTRING - (pos as i32).min(50));
    }
    subsequence(&q, &n).map(|gaps| SUBSEQUENCE - gaps.min(200))
}

/// Total gap length if all of `q`'s characters appear in `n` in order.
fn subsequence(q: &str, n: &str) -> Option<i32> {
    if q.chars().count() < 2 {
        return None;
    }
    let mut it = n.chars();
    let mut gaps = 0;
    let mut started = false;
    for qc in q.chars() {
        let mut skipped = 0;
        loop {
            let c = it.next()?;
            if c == qc {
                break;
            }
            skipped += 1;
        }
        if started {
            gaps += skipped;
        }
        started = true;
    }
    Some(gaps)
}

/// Something that can be found.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub name: &'a str,
    /// Extra words that also find it ("resolution" finds the Display page).
    pub keywords: &'a str,
    /// Added to the match score (frequently used apps).
    pub boost: i32,
}

/// Best matches first, at most `limit`. Returns (index, total score).
pub fn rank(query: &str, candidates: &[Candidate], limit: usize) -> Vec<(usize, i32)> {
    let mut hits: Vec<(usize, i32)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let by_name = score(query, c.name);
            let by_keyword = if c.keywords.is_empty() {
                None
            } else {
                c.keywords.split(',').filter_map(|k| score(query, k.trim())).max().map(|s| s - 150)
            };
            let s = by_name.max(by_keyword)?;
            Some((i, s + c.boost))
        })
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| normalize(candidates[a.0].name).cmp(&normalize(candidates[b.0].name))));
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_on_case_and_symbols() {
        assert_eq!(words("Windows PowerShell (x86)"), ["windows", "power", "shell", "x86"]);
        assert_eq!(words("Visual Studio Code"), ["visual", "studio", "code"]);
        assert_eq!(words("7-Zip File Manager"), ["7", "zip", "file", "manager"]);
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize("Café Ñandú"), "cafe nandu");
        assert_eq!(score("cafe", "Café").unwrap(), EXACT);
    }

    #[test]
    fn match_kinds_in_order() {
        assert_eq!(score("notepad", "Notepad"), Some(EXACT));
        assert!(score("note", "Notepad").unwrap() >= PREFIX);
        let word = score("code", "Visual Studio Code").unwrap();
        assert!((WORD_PREFIX - 50..=WORD_PREFIX).contains(&word), "{word}");
        assert_eq!(score("vsc", "Visual Studio Code"), Some(INITIALS));
        let sub = score("pad", "Notepad").unwrap();
        assert!((SUBSTRING - 50..=SUBSTRING).contains(&sub));
        let fuzzy = score("ntpd", "Notepad").unwrap();
        assert!((SUBSEQUENCE - 200..=SUBSEQUENCE).contains(&fuzzy));
        assert_eq!(score("xyz", "Notepad"), None);
        assert_eq!(score("", "Notepad"), None);
        assert_eq!(score("x", "Xbox"), Some(PREFIX + 12));
    }

    #[test]
    fn multi_word_queries() {
        assert_eq!(score("stu cod", "Visual Studio Code"), Some(WORD_PREFIX));
        assert_eq!(score("code visual", "Visual Studio Code"), Some(WORD_PREFIX));
        assert_eq!(score("code paint", "Visual Studio Code"), None);
    }

    #[test]
    fn one_letter_does_not_fuzzy_match() {
        assert_eq!(score("q", "Notepad"), None);
        assert_eq!(score("n", "Calculator"), None); // no word starts with n; "n" alone is too weak
    }

    #[test]
    fn prefix_prefers_closer_length() {
        assert!(score("paint", "Paint").unwrap() > score("paint", "Paint 3D").unwrap());
        assert!(score("pa", "Paint").unwrap() > score("pa", "Paint 3D Preview").unwrap());
    }

    #[test]
    fn ranking_uses_score_then_boost_then_name() {
        let c = [
            Candidate { name: "Notepad++", keywords: "", boost: 0 },
            Candidate { name: "Notepad", keywords: "", boost: 0 },
            Candidate { name: "Sticky Notes", keywords: "", boost: 0 },
            Candidate { name: "Calculator", keywords: "", boost: 0 },
        ];
        let r = rank("note", &c, 10);
        let names: Vec<&str> = r.iter().map(|(i, _)| c[*i].name).collect();
        assert_eq!(names, ["Notepad", "Notepad++", "Sticky Notes"]);

        let boosted = [Candidate { name: "Notepad++", keywords: "", boost: 100 }, Candidate { name: "Notepad", keywords: "", boost: 0 }];
        assert_eq!(rank("note", &boosted, 10)[0].0, 0);
    }

    #[test]
    fn keywords_find_but_rank_below_names() {
        let c = [
            Candidate { name: "Display", keywords: "resolution, screen, brightness", boost: 0 },
            Candidate { name: "Screen Recorder", keywords: "", boost: 0 },
        ];
        assert_eq!(rank("resolution", &c, 10).len(), 1);
        let r = rank("screen", &c, 10);
        assert_eq!(r[0].0, 1, "{r:?}");
        assert_eq!(r[1].0, 0);
    }

    #[test]
    fn limit_applies() {
        let c: Vec<Candidate> = (0..50).map(|_| Candidate { name: "App", keywords: "", boost: 0 }).collect();
        assert_eq!(rank("a", &c, 7).len(), 7);
    }
}
