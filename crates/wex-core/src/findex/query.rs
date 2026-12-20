//! What was typed in a search box, made ready for the index.
//!
//! Words are matched anywhere in a name, all of them, case- and
//! accent-insensitive. `"two words"` in quotes is one word with its space.
//! `ext:pdf` (or `*.pdf`) keeps names with that extension (`ext:jpg;png` any
//! of them); `folder:` keeps folders and `file:` files.

use crate::search::normalize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Folders,
    Files,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Folded words; each must appear in the name.
    pub terms: Vec<String>,
    /// Folded extensions without the dot; the name must end in one of them.
    pub exts: Vec<String>,
    pub only: Option<Only>,
}

impl Query {
    /// Nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && self.exts.is_empty()
    }

    /// The words as typed, joined: the whole name that would be an exact match.
    pub fn joined(&self) -> String {
        self.terms.join(" ")
    }
}

/// Split `text` into words, keeping quoted phrases together.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                if quoted || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.retain(|t| !t.is_empty());
    out
}

pub fn parse(text: &str) -> Query {
    let mut q = Query::default();
    for t in tokens(text) {
        let lower = normalize(&t);
        if let Some(rest) = lower.strip_prefix("ext:") {
            q.exts.extend(rest.split([';', ',']).map(|e| e.trim_start_matches('.').to_owned()).filter(|e| !e.is_empty()));
        } else if let Some(rest) = lower.strip_prefix("*.").filter(|r| !r.is_empty() && !r.contains(['*', '?'])) {
            q.exts.push(rest.to_owned());
        } else if lower == "folder:" || lower == "kind:folder" {
            q.only = Some(Only::Folders);
        } else if lower == "file:" || lower == "kind:file" {
            q.only = Some(Only::Files);
        } else {
            // Wildcards and path separators are not part of names.
            let w: String = lower.chars().filter(|c| !matches!(c, '*' | '?' | '\\' | '/')).collect();
            if !w.is_empty() {
                q.terms.push(w);
            }
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_filters_and_phrases() {
        let q = parse(r#"Report "Q3 plan"  ext:PDF;docx folder:"#);
        assert_eq!(q.terms, vec!["report", "q3 plan"]);
        assert_eq!(q.exts, vec!["pdf", "docx"]);
        assert_eq!(q.only, Some(Only::Folders));
        assert_eq!(q.joined(), "report q3 plan");
        let q = parse("*.jpg café");
        assert_eq!(q.exts, vec!["jpg"]);
        assert_eq!(q.terms, vec!["cafe"]);
        assert!(parse("   ").is_empty());
        assert!(parse("*").is_empty());
        assert!(!parse("file: x").is_empty());
        assert_eq!(parse("file:").only, Some(Only::Files));
        assert_eq!(parse(r"a\b").terms, vec!["ab"]);
    }
}
