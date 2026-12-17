//! Timer math for the taskbar clock. The clock sleeps until the next minute
//! boundary instead of ticking every second, so it costs no CPU while idle.

/// Milliseconds from `second:millis` within the current minute to the start
/// of the next minute, plus a small slack so we wake just after the boundary.
pub fn ms_until_next_minute(second: u32, millis: u32) -> u32 {
    let elapsed = second.min(59) * 1000 + millis.min(999);
    60_000 - elapsed + 20
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        assert_eq!(ms_until_next_minute(0, 0), 60_020);
        assert_eq!(ms_until_next_minute(59, 999), 21);
        assert_eq!(ms_until_next_minute(30, 500), 29_520);
        assert_eq!(ms_until_next_minute(61, 5000), 21, "leap seconds / bad input clamp");
    }
}
