//! Environment refresh: when Settings or `setx` change variables, Windows
//! broadcasts `WM_SETTINGCHANGE("Environment")`. The shell rebuilds its own
//! environment from the registry so programs it starts afterwards see the
//! new values (like Explorer does).

/// Parse a Windows environment block: `NAME=value\0...\0\0` in UTF-16.
/// Per-drive entries such as `=C:=C:\dir` keep their leading `=`.
pub fn parse_block(units: &[u16]) -> Vec<(String, String)> {
    units
        .split(|&u| u == 0)
        .take_while(|s| !s.is_empty())
        .filter_map(|s| {
            let s = String::from_utf16_lossy(s);
            let split = s.char_indices().skip(1).find(|&(_, c)| c == '=').map(|(i, _)| i)?;
            Some((s[..split].to_owned(), s[split + 1..].to_owned()))
        })
        .collect()
}

/// The changes that turn `current` into `fresh`: variables to set, and
/// names to remove. Names compare case-insensitively. Per-drive `=X:`
/// entries and names for which `keep` returns true are never removed.
pub fn diff(current: &[(String, String)], fresh: &[(String, String)], keep: impl Fn(&str) -> bool) -> (Vec<(String, String)>, Vec<String>) {
    let find = |list: &[(String, String)], name: &str| list.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
    let set = fresh.iter().filter(|(n, v)| find(current, n).as_deref() != Some(v.as_str())).cloned().collect();
    let remove =
        current.iter().filter(|(n, _)| !n.starts_with('=') && !keep(n) && find(fresh, n).is_none()).map(|(n, _)| n.clone()).collect();
    (set, remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn parses_blocks() {
        let b = block("A=1\0Path=C:\\x;C:\\y\0=C:=C:\\w\0EMPTY=\0\0IGNORED=1\0");
        let v = parse_block(&b);
        assert_eq!(
            v,
            vec![
                ("A".into(), "1".into()),
                ("Path".into(), "C:\\x;C:\\y".into()),
                ("=C:".into(), "C:\\w".into()),
                ("EMPTY".into(), "".into())
            ]
        );
        assert!(parse_block(&[]).is_empty());
    }

    #[test]
    fn diffs() {
        let cur = vec![
            ("PATH".into(), "a".into()),
            ("OLD".into(), "x".into()),
            ("=C:".into(), "C:\\".into()),
            ("WEXPLORER_SUPERVISED".into(), "1".into()),
            ("Same".into(), "s".into()),
        ];
        let fresh = vec![("Path".into(), "a;b".into()), ("NEW".into(), "n".into()), ("SAME".into(), "s".into())];
        let (set, remove) = diff(&cur, &fresh, |n| n.starts_with("WEXPLORER_"));
        assert_eq!(set, vec![("Path".to_owned(), "a;b".to_owned()), ("NEW".to_owned(), "n".to_owned())]);
        assert_eq!(remove, vec!["OLD".to_owned()]);
    }
}
