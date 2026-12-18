//! Calendar arithmetic for the clock's flyout: month grids, weekdays, week
//! numbers and month navigation. Proleptic Gregorian, no time zones.

/// A calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    /// 1..=12
    pub month: u32,
    /// 1..=31
    pub day: u32,
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> Date {
        Date { year, month, day }
    }

    pub fn is_valid(self) -> bool {
        (1..=12).contains(&self.month) && self.day >= 1 && self.day <= days_in_month(self.year, self.month)
    }

    /// 0 = Sunday … 6 = Saturday.
    pub fn weekday(self) -> u32 {
        // Days since 1970-01-01, which was a Thursday.
        ((self.days_since_epoch() % 7 + 7 + 4) % 7) as u32
    }

    /// Days since 1970-01-01 (negative before).
    pub fn days_since_epoch(self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = self.month as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    pub fn from_days_since_epoch(z: i64) -> Date {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        Date { year: (y + if m <= 2 { 1 } else { 0 }) as i32, month: m, day: d }
    }

    pub fn add_days(self, n: i64) -> Date {
        Date::from_days_since_epoch(self.days_since_epoch() + n)
    }

    /// The same day `n` months later (clamped to the month's length).
    pub fn add_months(self, n: i32) -> Date {
        let total = self.year * 12 + self.month as i32 - 1 + n;
        let (year, month) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        Date { year, month, day: self.day.min(days_in_month(year, month)) }
    }

    /// ISO 8601 week number (1..=53).
    pub fn iso_week(self) -> u32 {
        // The Thursday of this week decides the year.
        let wd = (self.weekday() + 6) % 7; // Monday = 0
        let thursday = self.add_days(3 - wd as i64);
        let jan1 = Date::new(thursday.year, 1, 1);
        ((thursday.days_since_epoch() - jan1.days_since_epoch()) / 7 + 1) as u32
    }
}

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// One cell of a month grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub date: Date,
    /// In the month shown (not a neighbour's spill-over).
    pub in_month: bool,
}

/// Six weeks of seven days covering `year`/`month`, starting on
/// `first_weekday` (0 = Sunday, 1 = Monday, …), as Windows' calendar does.
pub fn month_grid(year: i32, month: u32, first_weekday: u32) -> Vec<Cell> {
    let first = Date::new(year, month, 1);
    let lead = (first.weekday() + 7 - first_weekday % 7) % 7;
    let start = first.add_days(-(lead as i64));
    (0..42)
        .map(|i| {
            let date = start.add_days(i);
            Cell { date, in_month: date.month == month && date.year == year }
        })
        .collect()
}

/// Weekday indices in display order, starting at `first_weekday`.
pub fn weekday_order(first_weekday: u32) -> [u32; 7] {
    let mut out = [0; 7];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (first_weekday + i as u32) % 7;
    }
    out
}

/// Windows' LOCALE_IFIRSTDAYOFWEEK (0 = Monday … 6 = Sunday) → 0 = Sunday based.
pub fn first_weekday_from_locale(ifirstdayofweek: u32) -> u32 {
    (ifirstdayofweek % 7 + 1) % 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays() {
        assert_eq!(Date::new(1970, 1, 1).weekday(), 4);
        assert_eq!(Date::new(2000, 1, 1).weekday(), 6);
        assert_eq!(Date::new(2024, 2, 29).weekday(), 4);
        assert_eq!(Date::new(2026, 12, 18).weekday(), 5);
        assert_eq!(Date::new(1969, 12, 31).weekday(), 3);
    }

    #[test]
    fn epoch_round_trip() {
        for z in [-800_000_i64, -1, 0, 1, 365, 10_957, 20_000, 2_932_896] {
            assert_eq!(Date::from_days_since_epoch(z).days_since_epoch(), z);
        }
        assert_eq!(Date::from_days_since_epoch(0), Date::new(1970, 1, 1));
        assert_eq!(Date::new(2000, 3, 1).add_days(-1), Date::new(2000, 2, 29));
        assert_eq!(Date::new(1900, 3, 1).add_days(-1), Date::new(1900, 2, 28));
    }

    #[test]
    fn months() {
        assert_eq!(Date::new(2024, 1, 31).add_months(1), Date::new(2024, 2, 29));
        assert_eq!(Date::new(2024, 12, 15).add_months(1), Date::new(2025, 1, 15));
        assert_eq!(Date::new(2024, 1, 15).add_months(-1), Date::new(2023, 12, 15));
        assert_eq!(Date::new(2024, 3, 31).add_months(-13), Date::new(2023, 2, 28));
        assert!(!Date::new(2023, 2, 29).is_valid());
        assert!(Date::new(2024, 2, 29).is_valid());
    }

    #[test]
    fn iso_weeks() {
        assert_eq!(Date::new(2021, 1, 3).iso_week(), 53);
        assert_eq!(Date::new(2021, 1, 4).iso_week(), 1);
        assert_eq!(Date::new(2024, 12, 30).iso_week(), 1);
        assert_eq!(Date::new(2026, 12, 18).iso_week(), 51);
    }

    #[test]
    fn grid() {
        // December 2026 starts on a Tuesday.
        let g = month_grid(2026, 12, 1);
        assert_eq!(g.len(), 42);
        assert_eq!(g[0].date, Date::new(2026, 11, 30));
        assert!(!g[0].in_month);
        assert_eq!(g[1].date, Date::new(2026, 12, 1));
        assert!(g[1].in_month);
        assert_eq!(g.iter().filter(|c| c.in_month).count(), 31);
        // Sunday first: the 1st sits in column 2.
        let g = month_grid(2026, 12, 0);
        assert_eq!(g[2].date, Date::new(2026, 12, 1));
        // A month starting on the first weekday has no lead.
        let g = month_grid(2026, 2, 0);
        assert_eq!(g[0].date, Date::new(2026, 2, 1));
        assert_eq!(weekday_order(1), [1, 2, 3, 4, 5, 6, 0]);
        assert_eq!(first_weekday_from_locale(0), 1);
        assert_eq!(first_weekday_from_locale(6), 0);
    }
}
