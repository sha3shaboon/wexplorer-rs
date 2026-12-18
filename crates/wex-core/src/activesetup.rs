//! Active Setup: the per-user steps that installed software and Windows
//! components register machine-wide, under
//! `HKLM\Software\Microsoft\Active Setup\Installed Components\{id}`.
//!
//! Explorer runs them at sign-in, before any startup app: a component's
//! `StubPath` runs for a user who has no record of it yet in
//! `HKCU\...\Installed Components\{id}`, or whose recorded `Version` is
//! older than the machine's. Without explorer nothing would run them, and
//! a new account would miss what they set up (per-user shortcuts, settings,
//! first-run registration).

/// A component as registered for the machine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Component {
    /// The key name, usually a GUID in braces.
    pub id: String,
    /// The command line to run for each user (environment variables expanded).
    pub stub_path: String,
    /// `Version`, as written ("1,0,0,1" or "1.0.0.1").
    pub version: Option<String>,
    /// `IsInstalled`: 0 means switched off. Missing counts as installed.
    pub is_installed: bool,
}

/// What a user's own key says about a component (None: the user has none).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserRecord {
    pub version: Option<String>,
}

/// A version of up to four numbers, separated by commas or dots; missing
/// parts are 0. None when it is not one.
pub fn parse_version(s: &str) -> Option<[u32; 4]> {
    let s = s.trim().trim_end_matches('\0');
    if s.is_empty() {
        return None;
    }
    let mut v = [0u32; 4];
    for (i, part) in s.split([',', '.']).enumerate() {
        if i >= 4 {
            break;
        }
        v[i] = part.trim().parse().ok()?;
    }
    Some(v)
}

/// Whether `c` runs for a user whose record is `user`.
pub fn needs_run(c: &Component, user: Option<&UserRecord>) -> bool {
    if !c.is_installed || c.stub_path.trim().is_empty() {
        return false;
    }
    let Some(user) = user else { return true };
    match (c.version.as_deref().and_then(parse_version), user.version.as_deref().and_then(parse_version)) {
        (Some(machine), Some(mine)) => machine > mine,
        // The machine has a version and the user's record has none.
        (Some(_), None) => true,
        // Without a machine version, a record means it already ran.
        (None, _) => false,
    }
}

/// The components to run, in explorer's order (by key name), given each
/// one's user record. `name_filter` keeps only ids with that prefix.
pub fn plan<'a>(components: &'a [Component], user: impl Fn(&str) -> Option<UserRecord>, name_filter: Option<&str>) -> Vec<&'a Component> {
    let mut v: Vec<&Component> = components
        .iter()
        .filter(|c| name_filter.is_none_or(|f| c.id.starts_with(f)))
        .filter(|c| needs_run(c, user(&c.id).as_ref()))
        .collect();
    v.sort_by_key(|c| c.id.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp(id: &str, version: Option<&str>) -> Component {
        Component { id: id.into(), stub_path: "cmd /c exit".into(), version: version.map(Into::into), is_installed: true }
    }

    fn rec(version: Option<&str>) -> UserRecord {
        UserRecord { version: version.map(Into::into) }
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("1,0,0,1"), Some([1, 0, 0, 1]));
        assert_eq!(parse_version("11.0.22621"), Some([11, 0, 22621, 0]));
        assert_eq!(parse_version(" 2 , 5 "), Some([2, 5, 0, 0]));
        assert_eq!(parse_version("1,2,3,4,5"), Some([1, 2, 3, 4]));
        assert_eq!(parse_version("abc"), None);
        assert_eq!(parse_version(""), None);
        assert!(parse_version("1,10").unwrap() > parse_version("1,9,9,9").unwrap());
    }

    #[test]
    fn when_a_component_runs() {
        let c = comp("{A}", Some("1,0,0,2"));
        assert!(needs_run(&c, None), "a new user runs it");
        assert!(needs_run(&c, Some(&rec(Some("1,0,0,1")))), "an older record runs it again");
        assert!(!needs_run(&c, Some(&rec(Some("1,0,0,2")))), "the same version does not");
        assert!(!needs_run(&c, Some(&rec(Some("2.0")))), "nor a newer one");
        assert!(needs_run(&c, Some(&rec(None))), "a record without a version runs it");
        let unversioned = comp("{B}", None);
        assert!(needs_run(&unversioned, None));
        assert!(!needs_run(&unversioned, Some(&rec(None))));
        let off = Component { is_installed: false, ..comp("{C}", Some("1")) };
        assert!(!needs_run(&off, None));
        let empty = Component { stub_path: "  ".into(), ..comp("{D}", Some("1")) };
        assert!(!needs_run(&empty, None));
    }

    #[test]
    fn plan_orders_by_name_and_filters() {
        let cs = vec![comp("{b}", Some("1")), comp("{A}", Some("1")), comp("{c}", Some("1")), comp("WexTest", Some("1"))];
        let done = |id: &str| (id == "{c}").then(|| rec(Some("1")));
        let ids: Vec<&str> = plan(&cs, done, None).iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["WexTest", "{A}", "{b}"]);
        let ids: Vec<&str> = plan(&cs, |_| None, Some("Wex")).iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["WexTest"]);
    }
}
