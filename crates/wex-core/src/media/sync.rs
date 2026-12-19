//! Keeping pictures in step with sound: when a decoded video frame is due
//! against the audio clock, and when it is too late to show at all.

/// What to do with the next video frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Frame {
    /// Show it now.
    Show,
    /// Not yet: check again in this many seconds.
    Wait(f64),
    /// Too late: drop it and look at the next.
    Drop,
}

/// Frames later than this are dropped (if a later one is ready).
pub const LATE: f64 = 0.08;
/// Frames this close to due are shown (a refresh or so early).
pub const EARLY: f64 = 0.004;

/// Decides about a frame due at `pts` when the clock reads `clock`.
/// `next_ready` says a newer frame is already decoded (only then is a
/// late frame dropped, so slow machines still show something).
pub fn decide(pts: f64, clock: f64, next_ready: bool) -> Frame {
    let d = pts - clock;
    if d > EARLY {
        Frame::Wait(d.min(0.1))
    } else if d < -LATE && next_ready {
        Frame::Drop
    } else {
        Frame::Show
    }
}

/// A clock that runs from wall time when there is no audio (or while the
/// audio device has not started), and can be paused and set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    /// Media time at `at` (wall seconds).
    base: f64,
    at: f64,
    speed: f64,
    paused: bool,
}

impl Clock {
    pub fn new(now: f64) -> Clock {
        Clock { base: 0.0, at: now, speed: 1.0, paused: true }
    }

    pub fn get(&self, now: f64) -> f64 {
        if self.paused {
            self.base
        } else {
            self.base + (now - self.at) * self.speed
        }
    }

    pub fn set(&mut self, t: f64, now: f64) {
        self.base = t;
        self.at = now;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn pause(&mut self, paused: bool, now: f64) {
        if paused != self.paused {
            self.base = self.get(now);
            self.at = now;
            self.paused = paused;
        }
    }

    pub fn set_speed(&mut self, s: f64, now: f64) {
        self.base = self.get(now);
        self.at = now;
        self.speed = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions() {
        assert_eq!(decide(1.0, 1.0, false), Frame::Show);
        assert_eq!(decide(1.05, 1.0, true), Frame::Wait(0.050000000000000044));
        assert_eq!(decide(5.0, 1.0, true), Frame::Wait(0.1));
        assert_eq!(decide(1.0, 1.2, true), Frame::Drop);
        assert_eq!(decide(1.0, 1.2, false), Frame::Show);
    }

    #[test]
    fn clock_runs_pauses_and_speeds() {
        let mut c = Clock::new(10.0);
        assert_eq!(c.get(11.0), 0.0);
        c.pause(false, 11.0);
        assert_eq!(c.get(13.0), 2.0);
        c.set_speed(2.0, 13.0);
        assert_eq!(c.get(14.0), 4.0);
        c.pause(true, 14.0);
        assert_eq!(c.get(20.0), 4.0);
        c.set(30.0, 20.0);
        assert_eq!(c.get(25.0), 30.0);
        assert!(c.paused());
    }
}
