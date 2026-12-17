//! Splitting a typed command ("C:\Program Files\x.exe" -a, notepad foo.txt)
//! into the file to launch and its parameters, like the Run dialog does.

/// Possible `(file, params)` splits, best first.
///
/// A quoted first token is unambiguous. Otherwise the platform layer tries
/// each candidate in order and picks the first whose file exists, so
/// `C:\Program Files\App\app.exe --flag` works without quotes. The last
/// candidate (first whitespace-separated token) is the fallback when none
/// exists on disk, which lets ShellExecute resolve names via PATH and App
/// Paths.
pub fn candidate_splits(cmd: &str) -> Vec<(String, String)> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return Vec::new();
    }
    if let Some(rest) = cmd.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => vec![(rest[..end].to_owned(), rest[end + 1..].trim().to_owned())],
            None => vec![(rest.to_owned(), String::new())],
        };
    }
    // URLs and shell: URIs never take separate parameters.
    if cmd.contains("://") || cmd.to_ascii_lowercase().starts_with("shell:") {
        return vec![(cmd.to_owned(), String::new())];
    }
    let space_positions: Vec<usize> = cmd.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(i, _)| i).collect();
    let mut out = vec![(cmd.to_owned(), String::new())];
    for &i in space_positions.iter().rev() {
        let file = cmd[..i].trim_end();
        let params = cmd[i..].trim_start();
        if !file.is_empty() && out.last().map(|(f, _)| f.as_str()) != Some(file) {
            out.push((file.to_owned(), params.to_owned()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &str, b: &str) -> (String, String) {
        (a.to_owned(), b.to_owned())
    }

    #[test]
    fn quoted() {
        assert_eq!(candidate_splits(r#""C:\Program Files\x.exe" -a "b c""#), vec![s(r"C:\Program Files\x.exe", r#"-a "b c""#)]);
        assert_eq!(candidate_splits(r#""unterminated"#), vec![s("unterminated", "")]);
    }

    #[test]
    fn unquoted_longest_first() {
        let c = candidate_splits(r"C:\Program Files\App\app.exe --flag");
        assert_eq!(c[0], s(r"C:\Program Files\App\app.exe --flag", ""));
        assert_eq!(c[1], s(r"C:\Program Files\App\app.exe", "--flag"));
        assert_eq!(c.last().unwrap(), &s(r"C:\Program", r"Files\App\app.exe --flag"));
    }

    #[test]
    fn simple() {
        assert_eq!(candidate_splits("  notepad  "), vec![s("notepad", "")]);
        assert_eq!(candidate_splits("notepad a.txt"), vec![s("notepad a.txt", ""), s("notepad", "a.txt")]);
        assert_eq!(candidate_splits("a  b"), vec![s("a  b", ""), s("a", "b")], "runs of spaces collapse");
        assert!(candidate_splits("   ").is_empty());
    }

    #[test]
    fn urls() {
        assert_eq!(candidate_splits("https://example.com/a b"), vec![s("https://example.com/a b", "")]);
        assert_eq!(candidate_splits("shell:startup"), vec![s("shell:startup", "")]);
    }
}
