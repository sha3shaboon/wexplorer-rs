//! Touchpad gestures: three- and four-finger swipes and taps on a
//! precision touchpad, as Windows' shell answers them, each one settable.
//!
//! The shell reads the touchpad's own reports (HID usage page 0x0D,
//! usage 0x05); [`Frames`] puts a report's contacts together into one
//! frame, and [`Recognizer`] turns frames into [`Gesture`]s.

use serde::{Deserialize, Serialize};

/// What a gesture does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Nothing,
    TaskView,
    ShowDesktop,
    /// The window used before this one (a quick Alt+Tab).
    NextApp,
    /// Back the other way, through the least recently used.
    PreviousApp,
    NextDesktop,
    PreviousDesktop,
    Search,
    Start,
    Notifications,
    PlayPause,
    NextTrack,
    PreviousTrack,
    VolumeUp,
    VolumeDown,
}

impl Action {
    /// The choices Settings offers, with their labels.
    pub const CHOICES: &'static [(&'static str, &'static str)] = &[
        ("nothing", "Nothing"),
        ("task_view", "Task View"),
        ("show_desktop", "Show the desktop"),
        ("next_app", "Switch to the last app"),
        ("previous_app", "Switch back"),
        ("next_desktop", "Next desktop"),
        ("previous_desktop", "Previous desktop"),
        ("search", "Search"),
        ("start", "Start"),
        ("notifications", "Notifications"),
        ("play_pause", "Play or pause"),
        ("next_track", "Next track"),
        ("previous_track", "Previous track"),
        ("volume_up", "Volume up"),
        ("volume_down", "Volume down"),
    ];
}

/// `[gestures]` in the config: Windows' own defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GesturesConfig {
    pub enabled: bool,
    pub three_up: Action,
    pub three_down: Action,
    pub three_left: Action,
    pub three_right: Action,
    pub three_tap: Action,
    pub four_up: Action,
    pub four_down: Action,
    pub four_left: Action,
    pub four_right: Action,
    pub four_tap: Action,
}

impl Default for GesturesConfig {
    fn default() -> Self {
        GesturesConfig {
            enabled: true,
            three_up: Action::TaskView,
            three_down: Action::ShowDesktop,
            three_left: Action::NextApp,
            three_right: Action::PreviousApp,
            three_tap: Action::Search,
            four_up: Action::TaskView,
            four_down: Action::ShowDesktop,
            // The desktops follow the fingers, as on a phone.
            four_left: Action::NextDesktop,
            four_right: Action::PreviousDesktop,
            four_tap: Action::Notifications,
        }
    }
}

impl GesturesConfig {
    /// What `g` is set to do.
    pub fn action(&self, g: Gesture) -> Action {
        let four = g.fingers >= 4;
        match (four, g.kind) {
            (false, Kind::Up) => self.three_up,
            (false, Kind::Down) => self.three_down,
            (false, Kind::Left) => self.three_left,
            (false, Kind::Right) => self.three_right,
            (false, Kind::Tap) => self.three_tap,
            (true, Kind::Up) => self.four_up,
            (true, Kind::Down) => self.four_down,
            (true, Kind::Left) => self.four_left,
            (true, Kind::Right) => self.four_right,
            (true, Kind::Tap) => self.four_tap,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Up,
    Down,
    Left,
    Right,
    Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gesture {
    /// 3 or 4 (five fingers count as four).
    pub fingers: u8,
    pub kind: Kind,
}

/// A finger on the pad. `x` and `y` are in pad widths (both axes share
/// the unit, so a distance means the same either way); y grows downwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// A swipe is this far (pad widths) on average.
pub const SWIPE: f32 = 0.10;
/// A tap moves less than this…
pub const TAP_SLOP: f32 = 0.03;
/// …and is over in this long.
pub const TAP_MS: u64 = 300;
/// The fourth finger can come this late and still make it a four-finger gesture.
const SETTLE_MS: u64 = 120;

#[derive(Debug, Clone)]
struct Track {
    start_ms: u64,
    fingers: u8,
    /// Where each finger came down.
    starts: Vec<Contact>,
    /// The furthest the fingers have gone, on average.
    moved: f32,
    fired: bool,
}

/// Frames in, gestures out. Fewer than three fingers is pointing and
/// scrolling, which is Windows' and the app's: nothing happens here.
#[derive(Debug, Clone, Default)]
pub struct Recognizer {
    track: Option<Track>,
}

impl Recognizer {
    /// One frame: the fingers on the pad now, at `t_ms`.
    pub fn frame(&mut self, t_ms: u64, contacts: &[Contact]) -> Option<Gesture> {
        let n = contacts.len();
        if n == 0 {
            let t = self.track.take()?;
            let quick = t_ms.saturating_sub(t.start_ms) <= TAP_MS;
            return (!t.fired && quick && t.moved < TAP_SLOP).then_some(Gesture { fingers: t.fingers, kind: Kind::Tap });
        }
        let fingers = n.min(4) as u8;
        match &mut self.track {
            None if n >= 3 => {
                self.track = Some(Track { start_ms: t_ms, fingers, starts: contacts.to_vec(), moved: 0.0, fired: false });
                return None;
            }
            None => return None,
            Some(t) => {
                // More fingers soon after the first: a bigger gesture, from here.
                if fingers > t.fingers && !t.fired && t_ms.saturating_sub(t.start_ms) <= SETTLE_MS {
                    t.fingers = fingers;
                    t.starts = contacts.to_vec();
                    t.moved = 0.0;
                    return None;
                }
                for c in contacts {
                    if !t.starts.iter().any(|s| s.id == c.id) {
                        t.starts.push(*c);
                    }
                }
            }
        }
        let t = self.track.as_mut()?;
        // How far the fingers that were there at the start have gone.
        let (mut dx, mut dy, mut k) = (0.0f32, 0.0f32, 0.0f32);
        for c in contacts {
            if let Some(s) = t.starts.iter().find(|s| s.id == c.id) {
                dx += c.x - s.x;
                dy += c.y - s.y;
                k += 1.0;
            }
        }
        if k == 0.0 {
            return None;
        }
        let (dx, dy) = (dx / k, dy / k);
        let d = (dx * dx + dy * dy).sqrt();
        t.moved = t.moved.max(d);
        // One action per gesture, and only while all its fingers are down.
        if t.fired || (n as u8) < t.fingers.min(3) || d < SWIPE {
            return None;
        }
        t.fired = true;
        let kind = if dx.abs() > dy.abs() {
            if dx < 0.0 {
                Kind::Left
            } else {
                Kind::Right
            }
        } else if dy < 0.0 {
            Kind::Up
        } else {
            Kind::Down
        };
        Some(Gesture { fingers: t.fingers, kind })
    }

    /// The pad went quiet (no report for a while): forget the gesture.
    pub fn reset(&mut self) {
        self.track = None;
    }
}

/// One finger as a report gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reported {
    pub contact: Contact,
    /// Still touching (the HID tip switch); false: it just lifted.
    pub tip: bool,
}

/// Puts a frame together. A touchpad in hybrid mode sends a frame over
/// several reports: the first says how many contacts the frame has, the
/// rest say 0.
#[derive(Debug, Clone, Default)]
pub struct Frames {
    expected: usize,
    got: Vec<Reported>,
}

impl Frames {
    /// One report; the touching contacts once the frame is whole.
    pub fn report(&mut self, contact_count: usize, contacts: &[Reported]) -> Option<Vec<Contact>> {
        if contact_count > 0 {
            self.expected = contact_count;
            self.got.clear();
        }
        if self.expected == 0 {
            return None;
        }
        self.got.extend_from_slice(contacts);
        if self.got.len() < self.expected {
            return None;
        }
        // Valid contacts come first; the rest are empty slots.
        self.got.truncate(self.expected);
        self.expected = 0;
        let frame = self.got.drain(..).filter(|r| r.tip).map(|r| r.contact).collect();
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fingers(n: u32, x: f32, y: f32) -> Vec<Contact> {
        (0..n).map(|i| Contact { id: i, x: x + i as f32 * 0.08, y }).collect()
    }

    /// Fingers down at (0.3, 0.3), moved by (dx, dy) over `steps` frames 8 ms apart, then up.
    fn swipe(r: &mut Recognizer, n: u32, dx: f32, dy: f32) -> Vec<Gesture> {
        let mut out = Vec::new();
        let steps = 10;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            out.extend(r.frame(s * 8, &fingers(n, 0.3 + dx * f, 0.3 + dy * f)));
        }
        out.extend(r.frame(steps * 8 + 8, &[]));
        out
    }

    #[test]
    fn swipes_go_the_way_the_fingers_do_once() {
        let mut r = Recognizer::default();
        assert_eq!(swipe(&mut r, 3, 0.0, -0.3), vec![Gesture { fingers: 3, kind: Kind::Up }], "one action however far");
        assert_eq!(swipe(&mut r, 3, 0.0, 0.2), vec![Gesture { fingers: 3, kind: Kind::Down }]);
        assert_eq!(swipe(&mut r, 4, -0.25, 0.05), vec![Gesture { fingers: 4, kind: Kind::Left }]);
        assert_eq!(swipe(&mut r, 5, 0.2, 0.0), vec![Gesture { fingers: 4, kind: Kind::Right }], "five count as four");
        assert_eq!(swipe(&mut r, 2, 0.0, 0.4), vec![], "two fingers scroll: not ours");
        assert_eq!(swipe(&mut r, 3, 0.05, 0.0), vec![], "a short drift is not a swipe");
    }

    #[test]
    fn a_quick_still_touch_is_a_tap() {
        let mut r = Recognizer::default();
        assert_eq!(r.frame(0, &fingers(3, 0.5, 0.5)), None);
        assert_eq!(r.frame(60, &fingers(3, 0.51, 0.5)), None);
        // The fingers come up one by one.
        assert_eq!(r.frame(90, &fingers(1, 0.51, 0.5)), None);
        assert_eq!(r.frame(100, &[]), Some(Gesture { fingers: 3, kind: Kind::Tap }));
        // Held too long: a rest, not a tap.
        r.frame(0, &fingers(4, 0.5, 0.5));
        r.frame(400, &fingers(4, 0.5, 0.5));
        assert_eq!(r.frame(410, &[]), None);
    }

    #[test]
    fn a_late_fourth_finger_makes_it_four() {
        let mut r = Recognizer::default();
        r.frame(0, &fingers(3, 0.3, 0.3));
        r.frame(40, &fingers(4, 0.3, 0.3));
        assert_eq!(r.frame(120, &[]), Some(Gesture { fingers: 4, kind: Kind::Tap }));
    }

    #[test]
    fn windows_defaults_and_frames_from_several_reports() {
        let c = GesturesConfig::default();
        assert_eq!(c.action(Gesture { fingers: 3, kind: Kind::Up }), Action::TaskView);
        assert_eq!(c.action(Gesture { fingers: 3, kind: Kind::Down }), Action::ShowDesktop);
        assert_eq!(c.action(Gesture { fingers: 3, kind: Kind::Tap }), Action::Search);
        assert_eq!(c.action(Gesture { fingers: 4, kind: Kind::Left }), Action::NextDesktop);
        assert_eq!(c.action(Gesture { fingers: 4, kind: Kind::Tap }), Action::Notifications);
        for (key, _) in Action::CHOICES {
            let a: Action =
                toml::from_str::<std::collections::BTreeMap<String, Action>>(&format!("a = \"{key}\"")).expect("every choice parses")["a"];
            let back = toml::to_string(&std::collections::BTreeMap::from([("a", a)])).unwrap();
            assert_eq!(back.trim(), format!("a = \"{key}\""));
        }

        let finger = |id, tip| Reported { contact: Contact { id, x: 0.0, y: 0.0 }, tip };
        let mut f = Frames::default();
        assert_eq!(f.report(3, &[finger(0, true), finger(1, true)]), None, "two of three");
        let frame = f.report(0, &[finger(2, false)]).expect("whole");
        assert_eq!(frame.iter().map(|c| c.id).collect::<Vec<_>>(), vec![0, 1], "a lifted finger is not in it");
        assert_eq!(f.report(0, &[finger(0, true)]), None, "a stray report without a count");
    }
}
