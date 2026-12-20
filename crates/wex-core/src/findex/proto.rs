//! Requests and answers on the search pipe: one line of JSON each way.
//!
//! The machine-wide service listens on [`SERVICE_PIPE`]; the per-user indexer,
//! when there is no service, on [`user_pipe`] for that user. Both answer
//! only with what the asking user could see by opening the folders
//! themselves.

use serde::{Deserialize, Serialize};

/// The service's name for the Service Control Manager.
pub const SERVICE_NAME: &str = "WexSearch";
pub const SERVICE_DISPLAY: &str = "wexplorer Search";
pub const SERVICE_DESCRIPTION: &str =
    "Keeps an index of file and folder names for instant search in wexplorer's Start and Files. Answers each user only with what they can open.";

pub const SERVICE_PIPE: &str = r"\\.\pipe\wexplorer-search";

/// The per-user indexer's pipe, by the user's SID.
pub fn user_pipe(sid: &str) -> String {
    format!(r"\\.\pipe\wexplorer-search-{sid}")
}

/// The longest request line read.
pub const MAX_REQUEST: usize = 16 * 1024;
pub const MAX_LIMIT: usize = 500;

fn default_limit() -> usize {
    50
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// What was typed (see [`super::query`]).
    #[serde(default)]
    pub q: String,
    /// Only in this folder and below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

impl Default for Request {
    fn default() -> Self {
        Request { q: String::new(), scope: None, limit: default_limit() }
    }
}

impl Request {
    pub fn new(q: &str, scope: Option<&str>, limit: usize) -> Request {
        Request { q: q.to_owned(), scope: scope.map(str::to_owned), limit }
    }

    pub fn to_line(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn from_line(line: &str) -> Option<Request> {
        let mut r: Request = serde_json::from_str(line.trim()).ok()?;
        r.limit = r.limit.clamp(1, MAX_LIMIT);
        Some(r)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HitOut {
    pub path: String,
    #[serde(default)]
    pub dir: bool,
    #[serde(default)]
    pub size: u64,
    /// FILETIME (100 ns ticks since 1601), 0 if unknown.
    #[serde(default)]
    pub modified: u64,
}

impl HitOut {
    /// The last part of the path.
    pub fn name(&self) -> &str {
        self.path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(&self.path)
    }

    /// The folder it is in.
    pub fn folder(&self) -> &str {
        let p = self.path.trim_end_matches('\\');
        match p.rfind('\\') {
            Some(i) if i > 0 && p[..i].ends_with(':') => &p[..=i],
            Some(i) => &p[..i],
            None => "",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Response {
    #[serde(default)]
    pub hits: Vec<HitOut>,
    /// Matches the user can see among those looked at. Matches the user
    /// cannot see are not counted anywhere, so an answer says nothing about
    /// them, not even that they exist.
    #[serde(default)]
    pub total: usize,
    /// There are more matches than were looked at.
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub ms: f64,
    /// Every volume is listed and being kept current.
    #[serde(default)]
    pub ready: bool,
    /// Names in the index.
    #[serde(default)]
    pub entries: usize,
    /// What the index covers: drives, or folders.
    #[serde(default)]
    pub covers: Vec<String>,
    /// "service" or "user".
    #[serde(default)]
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn to_line(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn from_line(line: &str) -> Option<Response> {
        serde_json::from_str(line.trim()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let r = Request::new("report ext:pdf", Some(r"C:\Users\ann"), 20);
        let line = r.to_line();
        assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
        assert_eq!(Request::from_line(&line), Some(r));
        let r = Request::from_line(r#"{"q":"x","limit":100000}"#).unwrap();
        assert_eq!(r.limit, MAX_LIMIT);
        assert_eq!(Request::from_line(r#"{"q":"x"}"#).unwrap().limit, 50);
        assert!(Request::from_line("nope").is_none());
        let a = Response {
            hits: vec![HitOut { path: r"C:\a\b.txt".into(), dir: false, size: 3, modified: 9 }],
            total: 2,
            more: true,
            ready: true,
            mode: "service".into(),
            ..Default::default()
        };
        assert_eq!(Response::from_line(&a.to_line()), Some(a));
        assert_eq!(user_pipe("S-1-5-21-1"), r"\\.\pipe\wexplorer-search-S-1-5-21-1");
    }

    #[test]
    fn names_and_folders() {
        let h = |p: &str| HitOut { path: p.into(), ..Default::default() };
        assert_eq!(h(r"C:\a\b.txt").name(), "b.txt");
        assert_eq!(h(r"C:\a\b.txt").folder(), r"C:\a");
        assert_eq!(h(r"C:\a").folder(), r"C:\");
        assert_eq!(h(r"C:\a\").name(), "a");
    }
}
