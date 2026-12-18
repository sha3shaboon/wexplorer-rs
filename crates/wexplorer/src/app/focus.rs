//! The focus timer: a stretch of work started from Start or the desktop,
//! counted down on the desktop and ended with a notification.

use std::time::{Duration, Instant};

/// Minutes a focus session lasts.
pub const MINUTES: u32 = 25;

#[derive(Debug, Default, Clone)]
pub struct FocusTimer {
    pub ends: Option<Instant>,
}

impl FocusTimer {
    pub fn running(&self) -> bool {
        self.ends.is_some_and(|e| e > Instant::now())
    }

    /// Time left (the whole session when not running).
    pub fn left(&self) -> Duration {
        match self.ends {
            Some(e) => e.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(MINUTES as u64 * 60),
        }
    }

    /// Start a session, or stop the one running.
    pub fn toggle(&mut self) {
        self.ends = if self.running() { None } else { Some(Instant::now() + Duration::from_secs(MINUTES as u64 * 60)) };
    }

    /// "25:00"
    #[allow(dead_code)] // the desktop's focus widget
    pub fn clock(&self) -> String {
        let s = self.left().as_secs();
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// For Start's chip: "Focus 25 min" or "Focus · 18 min left".
    pub fn label(&self) -> String {
        if self.running() {
            format!("Focus \u{00B7} {} min left", self.left().as_secs().div_ceil(60))
        } else {
            format!("Focus {MINUTES} min")
        }
    }
}
