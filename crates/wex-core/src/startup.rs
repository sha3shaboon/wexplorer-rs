//! Startup apps: what runs at sign-in, in which order.
//!
//! Explorer's order is HKLM RunOnce (administrators only), HKLM Run, HKCU
//! Run, the all-users Startup folder, the user's Startup folder, then HKCU
//! RunOnce. Entries switched off in Settings > Apps > Startup (or Task
//! Manager) are marked in the `StartupApproved` keys and skipped.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    MachineRunOnce,
    MachineRun,
    /// `HKLM\Software\WOW6432Node\...\Run` (32-bit apps on 64-bit Windows).
    MachineRun32,
    UserRun,
    CommonStartupFolder,
    UserStartupFolder,
    UserRunOnce,
}

impl Source {
    pub fn is_run_once(self) -> bool {
        matches!(self, Source::MachineRunOnce | Source::UserRunOnce)
    }

    pub fn is_folder(self) -> bool {
        matches!(self, Source::CommonStartupFolder | Source::UserStartupFolder)
    }
}

/// One candidate as read from the registry or a Startup folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub source: Source,
    /// Registry value name, or file name for folder items.
    pub name: String,
    /// Command line (registry, environment variables already expanded) or file path (folders).
    pub command: String,
    /// The `StartupApproved` value for this entry, if any.
    pub approved: Option<Vec<u8>>,
}

/// When a RunOnce value is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delete {
    Never,
    /// Default for RunOnce: delete first, so a crashing entry cannot loop.
    BeforeRun,
    /// `!` prefix: delete only once the program started.
    AfterRun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub source: Source,
    /// The registry value name, exactly as stored (needed to delete it).
    pub name: String,
    pub command: String,
    pub delete: Delete,
}

/// `StartupApproved` values are 12 bytes; an odd first byte (03, 07) means
/// the user switched the entry off.
pub fn is_disabled(approved: Option<&[u8]>) -> bool {
    approved.and_then(|b| b.first()).is_some_and(|b| b & 1 == 1)
}

/// Order, filter and annotate the entries. `elevated`: HKLM RunOnce only runs
/// for an elevated shell. `name_filter` keeps only names with that prefix
/// (the self-test uses it to run its own entries and nothing else).
pub fn plan(mut entries: Vec<Entry>, elevated: bool, name_filter: Option<&str>) -> Vec<Launch> {
    entries.sort_by_key(|e| e.source); // stable: keeps registry/folder order within a source
    entries
        .into_iter()
        .filter(|e| elevated || e.source != Source::MachineRunOnce)
        .filter(|e| name_filter.is_none_or(|f| e.name.starts_with(f)))
        .filter(|e| e.source.is_run_once() || !is_disabled(e.approved.as_deref()))
        .filter(|e| !e.command.trim().is_empty())
        .map(|e| {
            let delete = if !e.source.is_run_once() {
                Delete::Never
            } else if e.name.trim_start_matches('*').starts_with('!') {
                Delete::AfterRun
            } else {
                Delete::BeforeRun
            };
            Launch { source: e.source, name: e.name, command: e.command, delete }
        })
        .collect()
}

/// Startup folder files worth launching (not `desktop.ini` and other hidden helpers).
pub fn is_launchable_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !(lower == "desktop.ini" || lower.starts_with('.') || lower.ends_with(".tmp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(source: Source, name: &str, approved: Option<&[u8]>) -> Entry {
        Entry { source, name: name.into(), command: format!("{name}.exe"), approved: approved.map(|a| a.to_vec()) }
    }

    #[test]
    fn order_follows_explorer() {
        let entries = vec![
            e(Source::UserRunOnce, "once", None),
            e(Source::UserStartupFolder, "folder.lnk", None),
            e(Source::UserRun, "user", None),
            e(Source::MachineRun32, "m32", None),
            e(Source::MachineRun, "m", None),
            e(Source::CommonStartupFolder, "common.lnk", None),
            e(Source::MachineRunOnce, "monce", None),
        ];
        let names: Vec<String> = plan(entries.clone(), true, None).into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["monce", "m", "m32", "user", "common.lnk", "folder.lnk", "once"]);
        let names: Vec<String> = plan(entries, false, None).into_iter().map(|l| l.name).collect();
        assert!(!names.contains(&"monce".to_owned()), "HKLM RunOnce needs an elevated shell");
    }

    #[test]
    fn disabled_entries_are_skipped() {
        let entries = vec![
            e(Source::UserRun, "on", Some(&[2, 0, 0, 0])),
            e(Source::UserRun, "off", Some(&[3, 0, 0, 0])),
            e(Source::UserRun, "off7", Some(&[7])),
            e(Source::UserRun, "on6", Some(&[6])),
            e(Source::UserRun, "noval", None),
            e(Source::UserRunOnce, "once", Some(&[3])),
        ];
        let names: Vec<String> = plan(entries, false, None).into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["on", "on6", "noval", "once"], "StartupApproved does not apply to RunOnce");
        assert!(!is_disabled(Some(&[])));
    }

    #[test]
    fn run_once_delete_rules() {
        let entries = vec![
            e(Source::UserRunOnce, "plain", None),
            e(Source::UserRunOnce, "!after", None),
            e(Source::UserRunOnce, "*!both", None),
            e(Source::UserRun, "run", None),
        ];
        let d: Vec<Delete> = plan(entries, false, None).into_iter().map(|l| l.delete).collect();
        assert_eq!(d, [Delete::Never, Delete::BeforeRun, Delete::AfterRun, Delete::AfterRun]);
    }

    #[test]
    fn filter_and_empty_commands() {
        let mut blank = e(Source::UserRun, "WexBlank", None);
        blank.command = "  ".into();
        let entries = vec![e(Source::UserRun, "WexTest1", None), e(Source::UserRun, "Other", None), blank];
        let names: Vec<String> = plan(entries, false, Some("Wex")).into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["WexTest1"]);
    }

    #[test]
    fn folder_files() {
        assert!(is_launchable_file("App.lnk"));
        assert!(!is_launchable_file("desktop.ini"));
        assert!(!is_launchable_file("Desktop.INI"));
    }
}
