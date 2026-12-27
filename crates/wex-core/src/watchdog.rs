//! Supervisor policy. The `wexplorer` launcher process runs the real shell
//! as a child and decides what to do when it exits, so a crash never
//! leaves the user at a black screen.

use std::collections::VecDeque;

/// The shell exited on purpose (user picked "Exit").
pub const EXIT_CLEAN: u32 = 0;
/// The shell wants to be restarted (e.g. after an update). Not counted as a crash.
pub const EXIT_RESTART: u32 = 0x5745_0001;
/// The user asked to switch back to the fallback shell (explorer.exe).
pub const EXIT_FALLBACK: u32 = 0x5745_0002;
/// The supervisor ended the shell because it stopped answering. Counted as
/// a crash.
pub const EXIT_HUNG: u32 = 0x5745_0010;

/// Whether the shell has stopped answering: fed one observation per check
/// (did its window answer?), it says when the silence has lasted `limit_ms`.
#[derive(Debug, Clone, Default)]
pub struct HangClock {
    limit_ms: u64,
    silent_since: Option<u64>,
}

impl HangClock {
    /// `limit_secs` of 0 turns it off.
    pub fn new(limit_secs: u64) -> Self {
        Self { limit_ms: limit_secs.saturating_mul(1000), silent_since: None }
    }

    /// Record a check at `now_ms`; true once it has been silent for the limit.
    pub fn observe(&mut self, answered: bool, now_ms: u64) -> bool {
        if answered || self.limit_ms == 0 {
            self.silent_since = None;
            return false;
        }
        let since = *self.silent_since.get_or_insert(now_ms);
        now_ms.saturating_sub(since) >= self.limit_ms
    }

    /// How long it has been silent.
    pub fn silent_ms(&self, now_ms: u64) -> u64 {
        self.silent_since.map(|s| now_ms.saturating_sub(s)).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Start the shell again.
    Restart,
    /// Give up and start the fallback shell.
    Fallback,
    /// Do nothing more (clean exit or the session is ending).
    Stop,
}

#[derive(Debug, Clone)]
pub struct CrashPolicy {
    max_restarts: u32,
    window_ms: u64,
    crashes: VecDeque<u64>,
}

impl CrashPolicy {
    pub fn new(max_restarts: u32, window_secs: u64) -> Self {
        Self { max_restarts, window_ms: window_secs.saturating_mul(1000), crashes: VecDeque::new() }
    }

    /// `now_ms` is any monotonic clock in milliseconds.
    pub fn on_exit(&mut self, exit_code: u32, now_ms: u64, session_ending: bool) -> Decision {
        if session_ending {
            return Decision::Stop;
        }
        match exit_code {
            EXIT_CLEAN => Decision::Stop,
            EXIT_RESTART => Decision::Restart,
            EXIT_FALLBACK => Decision::Fallback,
            _ => {
                self.crashes.push_back(now_ms);
                while self.crashes.front().is_some_and(|&t| now_ms.saturating_sub(t) > self.window_ms) {
                    self.crashes.pop_front();
                }
                if self.crashes.len() as u32 > self.max_restarts {
                    Decision::Fallback
                } else {
                    Decision::Restart
                }
            }
        }
    }

    /// Recent crashes still inside the window.
    pub fn recent_crashes(&self) -> usize {
        self.crashes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hang_clock() {
        let mut h = HangClock::new(10);
        assert!(!h.observe(false, 1000));
        assert!(!h.observe(false, 9000));
        assert_eq!(h.silent_ms(9000), 8000);
        // An answer starts it over.
        assert!(!h.observe(true, 10_000));
        assert!(!h.observe(false, 12_000));
        assert!(!h.observe(false, 21_000));
        assert!(h.observe(false, 22_000));
        assert!(!HangClock::new(0).observe(false, 1_000_000), "0 is off");
        // A hang counts as a crash.
        let mut p = CrashPolicy::new(1, 60);
        assert_eq!(p.on_exit(EXIT_HUNG, 0, false), Decision::Restart);
        assert_eq!(p.on_exit(EXIT_HUNG, 1000, false), Decision::Fallback);
    }

    #[test]
    fn clean_and_special_exits() {
        let mut p = CrashPolicy::new(3, 60);
        assert_eq!(p.on_exit(EXIT_CLEAN, 0, false), Decision::Stop);
        assert_eq!(p.on_exit(EXIT_RESTART, 0, false), Decision::Restart);
        assert_eq!(p.on_exit(EXIT_FALLBACK, 0, false), Decision::Fallback);
        assert_eq!(p.recent_crashes(), 0);
        assert_eq!(p.on_exit(0xC000_0005, 0, true), Decision::Stop, "logoff wins");
    }

    #[test]
    fn crash_loop_falls_back() {
        let mut p = CrashPolicy::new(3, 60);
        for t in [0, 1000, 2000] {
            assert_eq!(p.on_exit(0xC000_0005, t, false), Decision::Restart);
        }
        assert_eq!(p.on_exit(101, 3000, false), Decision::Fallback);
    }

    #[test]
    fn old_crashes_expire() {
        let mut p = CrashPolicy::new(1, 60);
        assert_eq!(p.on_exit(1, 0, false), Decision::Restart);
        assert_eq!(p.on_exit(1, 61_000, false), Decision::Restart);
        assert_eq!(p.recent_crashes(), 1);
        assert_eq!(p.on_exit(1, 62_000, false), Decision::Fallback);
    }

    #[test]
    fn zero_restarts_means_immediate_fallback() {
        let mut p = CrashPolicy::new(0, 60);
        assert_eq!(p.on_exit(1, 0, false), Decision::Fallback);
    }
}
