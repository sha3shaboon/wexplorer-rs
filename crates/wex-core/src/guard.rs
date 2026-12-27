//! Guarded internals (M26): the pieces of Windows the shell uses that
//! Microsoft does not document, each checked at start.
//!
//! A Windows update can change any of them. When one stops answering as
//! it should, only the feature built on it hides itself; the Windows
//! compatibility page in Settings says which, and why, and the first time
//! one hides a single notification points there. CI forces each check to
//! fail (`WEX_BREAK`) and checks the fallback.

use crate::i18n::{tr, tr_fmt};
use std::collections::BTreeSet;

/// One undocumented piece, named by the feature built on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Guard {
    /// `IVirtualDesktopManagerInternal` and friends: Task View's desktops.
    VirtualDesktops,
    /// `IPolicyConfig`: choosing the sound output in quick settings.
    AudioOutput,
    /// `IRadioManager`: the airplane mode tile.
    Airplane,
    /// The CloudStore blob behind night light: its tile.
    NightLight,
    /// `ITipInvocation`: the touch keyboard opening on a tap.
    TouchKeyboard,
    /// `wpndatabase.db`: the notification center and toasts.
    NotificationStore,
    /// `SetWindowCompositionAttribute`: blur behind glass surfaces.
    GlassBlur,
    /// `ShellAppRuntime.exe`: Store apps without Explorer.
    StoreApps,
    /// Recognising Windows' own toast banner, to hide it.
    ToastBanner,
}

impl Guard {
    pub const ALL: [Guard; 9] = [
        Guard::VirtualDesktops,
        Guard::AudioOutput,
        Guard::Airplane,
        Guard::NightLight,
        Guard::TouchKeyboard,
        Guard::NotificationStore,
        Guard::GlassBlur,
        Guard::StoreApps,
        Guard::ToastBanner,
    ];

    /// The short name used in `WEX_BREAK`, logs and the notice record.
    pub fn key(self) -> &'static str {
        match self {
            Guard::VirtualDesktops => "vdesk",
            Guard::AudioOutput => "audio",
            Guard::Airplane => "airplane",
            Guard::NightLight => "nightlight",
            Guard::TouchKeyboard => "touchkb",
            Guard::NotificationStore => "notifications",
            Guard::GlassBlur => "glass",
            Guard::StoreApps => "storeapps",
            Guard::ToastBanner => "toastbanner",
        }
    }

    pub fn from_key(k: &str) -> Option<Guard> {
        Guard::ALL.into_iter().find(|g| g.key().eq_ignore_ascii_case(k.trim()))
    }

    /// The feature, as the compatibility page names it.
    pub fn title(self) -> &'static str {
        match self {
            Guard::VirtualDesktops => tr("Virtual desktops"),
            Guard::AudioOutput => tr("Choosing the sound output"),
            Guard::Airplane => tr("Airplane mode"),
            Guard::NightLight => tr("Night light"),
            Guard::TouchKeyboard => tr("Touch keyboard on tap"),
            Guard::NotificationStore => tr("Notifications"),
            Guard::GlassBlur => tr("Blur behind glass"),
            Guard::StoreApps => tr("Store apps without Explorer"),
            Guard::ToastBanner => tr("Hiding Windows' own toast banner"),
        }
    }

    /// What the person sees instead while it is hidden.
    pub fn fallback(self) -> &'static str {
        match self {
            Guard::VirtualDesktops => tr("Task View shows your windows without desktops."),
            Guard::AudioOutput => tr("The output list is hidden; Windows Settings > Sound still switches it."),
            Guard::Airplane => tr("The airplane tile is hidden; Wi-Fi and Bluetooth tiles still work."),
            Guard::NightLight => tr("The night light tile is hidden; Windows Settings > Display has it."),
            Guard::TouchKeyboard => tr("Open the touch keyboard from its tray button."),
            Guard::NotificationStore => tr("The notification center stays empty; apps still notify through Windows."),
            Guard::GlassBlur => tr("Glass surfaces are drawn see-through without blur."),
            Guard::StoreApps => tr("Store apps and Windows Settings may not open while Explorer is gone."),
            Guard::ToastBanner => tr("Windows' toast banner may show next to wexplorer's."),
        }
    }
}

/// What a guard's check found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// Not checked yet (or not needed on this machine).
    #[default]
    Untested,
    /// It answered as it should; the detail says how (a layout, a build).
    Working(String),
    /// It did not, so its feature is hidden.
    Hidden { reason: String, forced: bool },
}

impl Status {
    pub fn is_hidden(&self) -> bool {
        matches!(self, Status::Hidden { .. })
    }
    pub fn label(&self) -> &'static str {
        match self {
            Status::Untested => tr("Not checked"),
            Status::Working(_) => tr("Working"),
            Status::Hidden { .. } => tr("Hidden"),
        }
    }
    pub fn detail(&self) -> &str {
        match self {
            Status::Untested => "",
            Status::Working(d) => d,
            Status::Hidden { reason, .. } => reason,
        }
    }
}

/// Every guard's status, and which checks are forced to fail.
#[derive(Debug, Clone, Default)]
pub struct Guards {
    status: [Status; 9],
    broken: BTreeSet<Guard>,
}

fn index(g: Guard) -> usize {
    Guard::ALL.iter().position(|x| *x == g).unwrap_or(0)
}

impl Guards {
    /// `spec` is `WEX_BREAK`: `all`, or keys separated by commas.
    pub fn new(spec: Option<&str>) -> Guards {
        Guards { broken: forced(spec.unwrap_or("")), ..Default::default() }
    }

    pub fn is_forced(&self, g: Guard) -> bool {
        self.broken.contains(&g)
    }

    /// Record a check's answer. A forced guard fails whatever it found:
    /// run the check anyway, so the forced path costs the same.
    pub fn record(&mut self, g: Guard, found: Result<String, String>) -> &Status {
        let s = if self.is_forced(g) {
            Status::Hidden { reason: tr("Turned off for a test (WEX_BREAK).").into(), forced: true }
        } else {
            match found {
                Ok(d) => Status::Working(d),
                Err(reason) => Status::Hidden { reason, forced: false },
            }
        };
        self.status[index(g)] = s;
        &self.status[index(g)]
    }

    pub fn status(&self, g: Guard) -> &Status {
        &self.status[index(g)]
    }

    /// Whether the feature should hide. Untested counts as usable: the
    /// check runs when the feature is first wanted.
    pub fn hidden(&self, g: Guard) -> bool {
        self.status(g).is_hidden()
    }

    pub fn all(&self) -> impl Iterator<Item = (Guard, &Status)> {
        Guard::ALL.into_iter().map(move |g| (g, self.status(g)))
    }

    pub fn hidden_list(&self) -> Vec<Guard> {
        Guard::ALL.into_iter().filter(|g| self.hidden(*g)).collect()
    }
}

/// The guards `WEX_BREAK` names (`all` for every one; unknown keys ignored).
pub fn forced(spec: &str) -> BTreeSet<Guard> {
    if spec.trim().eq_ignore_ascii_case("all") {
        return Guard::ALL.into_iter().collect();
    }
    spec.split([',', ';', ' ']).filter_map(Guard::from_key).collect()
}

/// Which hidden features the person has already been told about, so each
/// break is told once: a feature that works again and breaks later is
/// told again. Kept as one key per line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Noticed {
    told: BTreeSet<Guard>,
}

impl Noticed {
    pub fn parse(text: &str) -> Noticed {
        Noticed { told: text.lines().filter_map(Guard::from_key).collect() }
    }

    pub fn to_text(&self) -> String {
        self.told.iter().map(|g| format!("{}\n", g.key())).collect()
    }

    /// From the guards' statuses now: the newly hidden features to tell
    /// about (forced ones are never told), marking them told; and forgets
    /// those that work again. Returns what to tell, and whether the record
    /// changed.
    pub fn update(&mut self, guards: &Guards) -> (Vec<Guard>, bool) {
        let before = self.told.clone();
        let mut tell = Vec::new();
        for (g, s) in guards.all() {
            match s {
                Status::Hidden { forced: false, .. } => {
                    if self.told.insert(g) {
                        tell.push(g);
                    }
                }
                Status::Working(_) => {
                    self.told.remove(&g);
                }
                _ => {}
            }
        }
        let changed = before != self.told;
        (tell, changed)
    }
}

/// The text of the one notification for features that just hid.
pub fn notice_text(hidden: &[Guard]) -> Option<(String, String)> {
    match hidden {
        [] => None,
        [g] => Some((
            tr_fmt("{feature} is turned off", &[("feature", &g.title())]),
            tr("A Windows update changed something it relies on. Settings > Windows compatibility has the details.").into(),
        )),
        many => Some((
            tr_fmt("{n} features are turned off", &[("n", &many.len())]),
            tr_fmt(
                "A Windows update changed what {features} rely on. Settings > Windows compatibility has the details.",
                &[("features", &many.iter().map(|g| g.title()).collect::<Vec<_>>().join(", "))],
            ),
        )),
    }
}

/// Which `IVirtualDesktopManagerInternal` layout to use on a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VdeskLayout {
    /// 22621.3085 to 22631 (Windows 11 22H2 and 23H2).
    V23,
    /// 26100 and later (24H2 on), with SwitchDesktopAndMoveForegroundView.
    V24,
}

/// The layout for `build`, and whether the build is a known one. A build
/// newer than any known gets the newest layout, to be used only after
/// harmless read calls answer sensibly; older than 22621, none.
pub fn vdesk_layout(build: u32) -> Option<(VdeskLayout, bool)> {
    match build {
        22621..=22631 => Some((VdeskLayout::V23, true)),
        22632..=26099 => Some((VdeskLayout::V24, false)),
        26100..=26999 => Some((VdeskLayout::V24, true)),
        27000.. => Some((VdeskLayout::V24, false)),
        _ => None,
    }
}

/// Whether the read calls of a virtual desktop check make sense: a few
/// desktops (1 to 100), the current one among them, every id distinct and
/// not all zeros.
pub fn vdesk_answers_sensible(ids: &[u128], current: u128) -> Result<(), String> {
    if ids.is_empty() || ids.len() > 100 {
        return Err(format!("{} desktops listed", ids.len()));
    }
    if ids.contains(&0) || current == 0 {
        return Err("a desktop without an id".into());
    }
    let distinct: BTreeSet<_> = ids.iter().collect();
    if distinct.len() != ids.len() {
        return Err("the same desktop listed twice".into());
    }
    if !ids.contains(&current) {
        return Err("the current desktop is not among those listed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_forcing() {
        for g in Guard::ALL {
            assert_eq!(Guard::from_key(g.key()), Some(g));
            assert!(!g.title().is_empty() && !g.fallback().is_empty());
        }
        assert_eq!(forced("all").len(), Guard::ALL.len());
        assert_eq!(forced("vdesk, audio,bogus"), [Guard::VirtualDesktops, Guard::AudioOutput].into_iter().collect());
        assert!(forced("").is_empty());
    }

    #[test]
    fn forced_guards_fail_whatever_was_found() {
        let mut g = Guards::new(Some("audio"));
        assert!(!g.hidden(Guard::AudioOutput), "untested is usable");
        g.record(Guard::AudioOutput, Ok("fine".into()));
        assert!(g.hidden(Guard::AudioOutput));
        g.record(Guard::Airplane, Ok("fine".into()));
        assert_eq!(g.status(Guard::Airplane), &Status::Working("fine".into()));
        g.record(Guard::NightLight, Err("no blob".into()));
        assert_eq!(g.hidden_list(), vec![Guard::AudioOutput, Guard::NightLight]);
    }

    #[test]
    fn each_break_is_told_once() {
        let mut n = Noticed::default();
        let mut g = Guards::new(Some("glass"));
        g.record(Guard::GlassBlur, Ok(String::new()));
        g.record(Guard::AudioOutput, Err("gone".into()));
        let (tell, changed) = n.update(&g);
        assert_eq!(tell, vec![Guard::AudioOutput], "forced ones are not told");
        assert!(changed);
        assert_eq!(n.update(&g), (vec![], false));
        let n2 = Noticed::parse(&n.to_text());
        assert_eq!(n2, n);
        // It works again, then breaks again: told again.
        g.record(Guard::AudioOutput, Ok(String::new()));
        assert_eq!(n.update(&g), (vec![], true));
        g.record(Guard::AudioOutput, Err("gone".into()));
        assert_eq!(n.update(&g).0, vec![Guard::AudioOutput]);
    }

    #[test]
    fn notice_texts() {
        assert!(notice_text(&[]).is_none());
        let (t, b) = notice_text(&[Guard::NightLight]).unwrap();
        assert!(t.starts_with("Night light") && b.contains("Windows compatibility"));
        let (t, b) = notice_text(&[Guard::NightLight, Guard::Airplane]).unwrap();
        assert!(t.starts_with("2 features") && b.contains("Airplane mode"));
    }

    #[test]
    fn vdesk_layouts_by_build() {
        assert_eq!(vdesk_layout(19045), None);
        assert_eq!(vdesk_layout(22631), Some((VdeskLayout::V23, true)));
        assert_eq!(vdesk_layout(26100), Some((VdeskLayout::V24, true)));
        assert_eq!(vdesk_layout(27842), Some((VdeskLayout::V24, false)));
        assert_eq!(vdesk_layout(23000), Some((VdeskLayout::V24, false)));
    }

    #[test]
    fn vdesk_sanity() {
        assert!(vdesk_answers_sensible(&[1, 2], 2).is_ok());
        assert!(vdesk_answers_sensible(&[], 1).is_err());
        assert!(vdesk_answers_sensible(&[1, 1], 1).is_err());
        assert!(vdesk_answers_sensible(&[1, 2], 3).is_err());
        assert!(vdesk_answers_sensible(&[0, 2], 2).is_err());
    }
}
