//! The lock screen (M28): what the curtain shows, what it keeps private,
//! how it moves from the curtain to signing in, and where things go.
//!
//! The curtain runs on Windows' secure desktop, before anyone has signed
//! in, so it shows nothing private: waiting notifications appear as an
//! app and a count ("Mail · 3"), never a sender or text. [`Notice`] has no
//! field for either, so nothing can leak by mistake.
//!
//! Signing in itself is Windows' job: the credential provider passes the
//! password typed here to Windows, and a PIN, Windows Hello or a security
//! key go to Windows' own sign-in, one tap away. This model only says
//! what is showing and what to do next.

use serde::{Deserialize, Serialize};

use crate::geom::Rect;
use crate::i18n::{tr, tr_fmt};

/// `[lock]` in the config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockConfig {
    /// wexplorer's lock screen replaces Windows' own (needs the install for
    /// every account: a service shows it on the secure desktop).
    pub enabled: bool,
    /// What's playing, with its controls.
    pub media: bool,
    /// Waiting notifications, as app and count only.
    pub notifications: bool,
    /// Battery and network.
    pub status: bool,
    /// Open on Windows' PIN box rather than the password (when the account
    /// has a PIN; the other is one tap away).
    pub pin_first: bool,
    /// Seconds without input before the sign-in goes back to the curtain.
    pub back_after_s: u32,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self { enabled: false, media: true, notifications: true, status: true, pin_first: false, back_after_s: 30 }
    }
}

impl LockConfig {
    pub fn sanitized(mut self) -> Self {
        self.back_after_s = self.back_after_s.clamp(10, 600);
        self
    }
}

/// A waiting notification as the lock screen may know it: whose, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub app: String,
    /// When it came (any clock that only goes up; only the order counts).
    pub at: u64,
}

/// One app's waiting notifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppCount {
    pub app: String,
    pub count: u32,
}

impl AppCount {
    /// "Mail · 3", or "Mail" for one.
    pub fn label(&self) -> String {
        if self.count == 1 {
            self.app.clone()
        } else {
            format!("{} \u{00B7} {}", self.app, self.count)
        }
    }
}

/// Notifications by app, the app with the newest first; at most `max`
/// apps, with the number of apps left out.
pub fn summarize(notices: &[Notice], max: usize) -> (Vec<AppCount>, usize) {
    let mut by_app: Vec<(String, u32, u64)> = Vec::new();
    for n in notices {
        let app = n.app.trim();
        if app.is_empty() {
            continue;
        }
        match by_app.iter_mut().find(|(a, _, _)| a == app) {
            Some(e) => {
                e.1 += 1;
                e.2 = e.2.max(n.at);
            }
            None => by_app.push((app.to_owned(), 1, n.at)),
        }
    }
    by_app.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let more = by_app.len().saturating_sub(max);
    let shown = by_app.into_iter().take(max).map(|(app, count, _)| AppCount { app, count }).collect();
    (shown, more)
}

/// "+2 more apps" for apps left out of the summary.
pub fn more_label(more: usize) -> Option<String> {
    match more {
        0 => None,
        1 => Some(tr("+1 more app").to_owned()),
        n => Some(tr_fmt("+{n} more apps", &[("n", &n)])),
    }
}

/// What's playing, as the curtain shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LockMedia {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

/// How far the PC reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Net {
    Offline,
    /// A network, but not the internet.
    Local,
    Internet,
}

/// Battery and network, for the corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockStatus {
    /// Percent and whether it is charging; `None` on a PC with no battery.
    pub battery: Option<(u8, bool)>,
    pub net: Net,
}

/// Which of Windows' own sign-in screens takes over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handoff {
    /// Windows' PIN box (Windows Hello PINs are checked by Windows alone).
    Pin,
    /// Windows' sign-in options: Hello, a security key, another user.
    Options,
}

/// Why the last try did not sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Wrong,
    /// Too many wrong tries: Windows makes you wait.
    LockedOut,
    /// Something else went wrong; Windows' own sign-in takes over.
    Other,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Failure::Wrong => tr("That didn't work. Try again."),
            Failure::LockedOut => tr("Too many tries. Wait a moment, then try again."),
            Failure::Other => tr("Something went wrong. Use Windows' sign-in options."),
        }
    }
}

/// Where the lock screen is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The clock and the rest; nothing to type.
    Curtain,
    /// wexplorer's password box.
    Password { failure: Option<Failure>, busy: bool },
    /// Windows' own sign-in is showing; wexplorer waits behind it.
    Windows(Handoff),
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// A key that asks to sign in (any but media and volume keys);
    /// `digit`: 0 to 9, which starts a PIN when the account has one.
    Key {
        digit: bool,
    },
    Click,
    /// The curtain dragged up by this share of the screen's height, let go.
    SwipeUp(f32),
    /// Seconds since the last input.
    Idle(u32),
    /// Enter in the password box.
    Submit,
    /// The *PIN* button.
    UsePin,
    /// The *Sign-in options* button.
    MoreOptions,
    /// Esc.
    Back,
    /// Windows' answer to a password, or Windows' own sign-in finished.
    Answer(Option<Failure>),
}

/// What the lock screen asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Pass the password typed to Windows.
    Try,
    /// Show Windows' own sign-in.
    Windows(Handoff),
    /// Windows signed in: the curtain goes.
    Done,
}

/// How far the curtain must be dragged up to open the sign-in.
pub const SWIPE_OPENS: f32 = 0.25;

/// What the account offers, for [`Stage::next`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Account {
    /// A Windows Hello PIN is set up.
    pub has_pin: bool,
}

impl Stage {
    const PASSWORD: Stage = Stage::Password { failure: None, busy: false };

    fn open(cfg: &LockConfig, acct: Account, digit: bool) -> (Stage, Option<Action>) {
        if acct.has_pin && (cfg.pin_first || digit) {
            (Stage::Windows(Handoff::Pin), Some(Action::Windows(Handoff::Pin)))
        } else {
            (Stage::PASSWORD, None)
        }
    }

    /// The next stage, and what to do.
    pub fn next(self, ev: Event, cfg: &LockConfig, acct: Account) -> (Stage, Option<Action>) {
        match (self, ev) {
            (Stage::Curtain, Event::Key { digit }) => Stage::open(cfg, acct, digit),
            (Stage::Curtain, Event::Click) => Stage::open(cfg, acct, false),
            (Stage::Curtain, Event::SwipeUp(share)) if share >= SWIPE_OPENS => Stage::open(cfg, acct, false),
            (Stage::Curtain, _) => (self, None),
            // Waiting for Windows: only its answer counts.
            (Stage::Password { busy: true, .. }, Event::Answer(answer)) => match answer {
                None => (Stage::Curtain, Some(Action::Done)),
                Some(Failure::Other) => (Stage::Windows(Handoff::Options), Some(Action::Windows(Handoff::Options))),
                Some(f) => (Stage::Password { failure: Some(f), busy: false }, None),
            },
            (Stage::Password { busy: true, .. }, _) => (self, None),
            (Stage::Windows(_), Event::Answer(None)) => (Stage::Curtain, Some(Action::Done)),
            (_, Event::Idle(s)) if s >= cfg.back_after_s => (Stage::Curtain, None),
            (_, Event::Back) => (Stage::Curtain, None),
            (Stage::Password { failure: Some(Failure::LockedOut), .. }, Event::Submit) => (self, None),
            (Stage::Password { .. }, Event::Submit) => (Stage::Password { failure: None, busy: true }, Some(Action::Try)),
            (Stage::Password { .. }, Event::UsePin) if acct.has_pin => (Stage::Windows(Handoff::Pin), Some(Action::Windows(Handoff::Pin))),
            (_, Event::MoreOptions) => (Stage::Windows(Handoff::Options), Some(Action::Windows(Handoff::Options))),
            _ => (self, None),
        }
    }
}

/// What the curtain has to show, for its layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shows {
    pub media: bool,
    /// Rows of the notification summary (apps, plus one for "+N more").
    pub notice_rows: usize,
    pub status: bool,
}

/// Where everything goes on a screen of `w` x `h` DIPs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LockLayout {
    pub clock: Rect,
    pub date: Rect,
    pub notices: Vec<Rect>,
    pub media: Option<Rect>,
    pub status: Option<Rect>,
    /// "Press a key or swipe up to sign in".
    pub hint: Rect,
    /// The sign-in card (shown on the sign-in stage).
    pub card: Rect,
}

/// The layout: the clock large in the upper third with the date under it,
/// notifications under the date, what's playing at the bottom middle,
/// battery and network in the bottom corner (the left one right to left).
pub fn layout(w: f32, h: f32, shows: Shows, rtl: bool) -> LockLayout {
    let clock_h = (h * 0.16).clamp(72.0, 168.0);
    let clock = Rect::new(0.0, h * 0.12, w, clock_h);
    let date = Rect::new(0.0, clock.bottom() + 4.0, w, 32.0);
    let row_w = 280.0f32.min(w - 48.0);
    let notices =
        (0..shows.notice_rows.min(6)).map(|i| Rect::new((w - row_w) / 2.0, date.bottom() + 28.0 + i as f32 * 40.0, row_w, 32.0)).collect();
    let media_w = 360.0f32.min(w - 48.0);
    let media = shows.media.then(|| Rect::new((w - media_w) / 2.0, h - 168.0, media_w, 88.0));
    let status = shows.status.then(|| {
        let r = Rect::new(w - 24.0 - 120.0, h - 24.0 - 32.0, 120.0, 32.0);
        if rtl {
            Rect::new(w - r.x - r.w, r.y, r.w, r.h)
        } else {
            r
        }
    });
    let hint = Rect::new(0.0, h - 64.0, w, 24.0);
    let card_w = 360.0f32.min(w - 48.0);
    let card = Rect::new((w - card_w) / 2.0, (h * 0.42).max(clock.y), card_w, 220.0);
    LockLayout { clock, date, notices, media, status, hint, card }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(app: &str, at: u64) -> Notice {
        Notice { app: app.into(), at }
    }

    #[test]
    fn summary_groups_by_app_newest_first() {
        let list = [n("Mail", 1), n("Teams", 5), n("Mail", 7), n("Mail", 3), n("Calendar", 2), n("  ", 9)];
        let (shown, more) = summarize(&list, 5);
        assert_eq!(
            shown,
            vec![
                AppCount { app: "Mail".into(), count: 3 },
                AppCount { app: "Teams".into(), count: 1 },
                AppCount { app: "Calendar".into(), count: 1 }
            ]
        );
        assert_eq!(more, 0);
        assert_eq!(shown[0].label(), "Mail \u{00B7} 3");
        assert_eq!(shown[1].label(), "Teams");
    }

    #[test]
    fn summary_caps_apps_and_counts_the_rest() {
        let list: Vec<Notice> = (0..8).map(|i| n(&format!("App{i}"), i)).collect();
        let (shown, more) = summarize(&list, 3);
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[0].app, "App7");
        assert_eq!(more, 5);
        assert_eq!(more_label(0), None);
        assert_eq!(more_label(1).as_deref(), Some("+1 more app"));
        assert_eq!(more_label(5).as_deref(), Some("+5 more apps"));
    }

    const NO_PIN: Account = Account { has_pin: false };
    const PIN: Account = Account { has_pin: true };
    const KEY: Event = Event::Key { digit: false };

    #[test]
    fn curtain_opens_on_key_click_or_a_long_enough_swipe() {
        let cfg = LockConfig::default();
        assert_eq!(Stage::Curtain.next(KEY, &cfg, PIN), (Stage::PASSWORD, None));
        assert_eq!(Stage::Curtain.next(Event::Click, &cfg, PIN), (Stage::PASSWORD, None));
        assert_eq!(Stage::Curtain.next(Event::SwipeUp(0.1), &cfg, PIN), (Stage::Curtain, None));
        assert_eq!(Stage::Curtain.next(Event::SwipeUp(0.3), &cfg, PIN), (Stage::PASSWORD, None));
        assert_eq!(Stage::Curtain.next(Event::Submit, &cfg, PIN), (Stage::Curtain, None));
    }

    #[test]
    fn a_digit_or_pin_first_goes_to_windows_pin_box_only_with_a_pin() {
        let cfg = LockConfig::default();
        let pin_box = (Stage::Windows(Handoff::Pin), Some(Action::Windows(Handoff::Pin)));
        assert_eq!(Stage::Curtain.next(Event::Key { digit: true }, &cfg, PIN), pin_box);
        assert_eq!(Stage::Curtain.next(Event::Key { digit: true }, &cfg, NO_PIN), (Stage::PASSWORD, None));
        let pin_first = LockConfig { pin_first: true, ..cfg.clone() };
        assert_eq!(Stage::Curtain.next(Event::Click, &pin_first, PIN), pin_box);
        assert_eq!(Stage::Curtain.next(Event::Click, &pin_first, NO_PIN), (Stage::PASSWORD, None));
        assert_eq!(Stage::PASSWORD.next(Event::UsePin, &cfg, PIN), pin_box);
        assert_eq!(Stage::PASSWORD.next(Event::UsePin, &cfg, NO_PIN), (Stage::PASSWORD, None));
        assert_eq!(Stage::Windows(Handoff::Pin).next(Event::Answer(None), &cfg, PIN), (Stage::Curtain, Some(Action::Done)));
    }

    #[test]
    fn a_try_waits_for_windows_and_its_answer() {
        let cfg = LockConfig::default();
        let (busy, act) = Stage::PASSWORD.next(Event::Submit, &cfg, NO_PIN);
        assert_eq!(act, Some(Action::Try));
        assert_eq!(busy, Stage::Password { failure: None, busy: true });
        // Keys, Esc, idle and the other buttons wait while Windows checks.
        for ev in [Event::Back, Event::Idle(999), Event::MoreOptions, Event::Submit] {
            assert_eq!(busy.next(ev, &cfg, NO_PIN), (busy, None));
        }
        let (wrong, _) = busy.next(Event::Answer(Some(Failure::Wrong)), &cfg, NO_PIN);
        assert_eq!(wrong, Stage::Password { failure: Some(Failure::Wrong), busy: false });
        assert_eq!(busy.next(Event::Answer(None), &cfg, NO_PIN), (Stage::Curtain, Some(Action::Done)));
        let other = busy.next(Event::Answer(Some(Failure::Other)), &cfg, NO_PIN);
        assert_eq!(other, (Stage::Windows(Handoff::Options), Some(Action::Windows(Handoff::Options))));
    }

    #[test]
    fn locked_out_does_not_send_more_tries() {
        let cfg = LockConfig::default();
        let out = Stage::Password { failure: Some(Failure::LockedOut), busy: false };
        assert_eq!(out.next(Event::Submit, &cfg, NO_PIN), (out, None));
    }

    #[test]
    fn windows_options_are_always_one_tap() {
        let cfg = LockConfig::default();
        let options = (Stage::Windows(Handoff::Options), Some(Action::Windows(Handoff::Options)));
        let wrong = Stage::Password { failure: Some(Failure::Wrong), busy: false };
        assert_eq!(wrong.next(Event::MoreOptions, &cfg, NO_PIN), options);
        assert_eq!(Stage::Windows(Handoff::Pin).next(Event::MoreOptions, &cfg, PIN), options);
    }

    #[test]
    fn sign_in_goes_back_to_the_curtain() {
        let cfg = LockConfig::default();
        assert_eq!(Stage::PASSWORD.next(Event::Back, &cfg, NO_PIN).0, Stage::Curtain);
        assert_eq!(Stage::PASSWORD.next(Event::Idle(29), &cfg, NO_PIN).0, Stage::PASSWORD);
        assert_eq!(Stage::PASSWORD.next(Event::Idle(30), &cfg, NO_PIN).0, Stage::Curtain);
        assert_eq!(Stage::Windows(Handoff::Pin).next(Event::Idle(30), &cfg, PIN).0, Stage::Curtain);
    }

    #[test]
    fn layout_fits_and_mirrors_the_corner() {
        let shows = Shows { media: true, notice_rows: 9, status: true };
        let l = layout(1920.0, 1080.0, shows, false);
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let inside = |r: &Rect| r.x >= 0.0 && r.y >= 0.0 && r.right() <= screen.w && r.bottom() <= screen.h;
        for r in [&l.clock, &l.date, &l.hint, &l.card] {
            assert!(inside(r), "{r:?}");
        }
        assert_eq!(l.notices.len(), 6, "at most six rows");
        assert!(l.notices.iter().all(inside));
        assert!(l.date.y >= l.clock.bottom());
        let media = l.media.unwrap();
        assert!(inside(&media) && media.y > l.notices.last().unwrap().bottom());
        let ltr = l.status.unwrap();
        assert!(ltr.x > 960.0);
        let rtl = layout(1920.0, 1080.0, shows, true).status.unwrap();
        assert!(rtl.x < 960.0 && (rtl.x - (1920.0 - ltr.right())).abs() < 0.01);
        let small = layout(320.0, 480.0, Shows::default(), false);
        assert!(small.card.right() <= 320.0 && small.media.is_none() && small.status.is_none());
    }

    #[test]
    fn config_defaults_and_limits() {
        let c = LockConfig::default();
        assert!(!c.enabled && c.media && c.notifications && !c.pin_first);
        assert_eq!(LockConfig { back_after_s: 1, ..c.clone() }.sanitized().back_after_s, 10);
        assert_eq!(LockConfig { back_after_s: 9999, ..c }.sanitized().back_after_s, 600);
    }
}
