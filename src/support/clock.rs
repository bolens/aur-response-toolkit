//! Local time and calendar dates.

use std::env;
use std::time::{SystemTime, UNIX_EPOCH};

/// Overrides the current time with seconds since 1970, for repeatable tests.
const TEST_NOW: &str = "AUR_TEST_NOW";

/// C's `struct tm`, as glibc and musl lay it out on Linux.
#[derive(Clone, Debug)]
#[repr(C)]
struct BrokenDown {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    week_day: i32,
    year_day: i32,
    daylight: i32,
    offset: i64,
    zone: usize,
}

unsafe extern "C" {
    fn localtime_r(time: &i64, result: &mut BrokenDown) -> usize;
}

/// One moment. A run reads the clock once, so all that it writes agrees.
#[derive(Clone, Debug)]
pub struct LocalTime {
    seconds: i64,
    parts: BrokenDown,
}

impl LocalTime {
    pub fn now() -> Self {
        let fixed = env::var(TEST_NOW).ok().and_then(|text| text.parse().ok());
        if let Some(seconds) = fixed {
            return Self::at(seconds);
        }
        let seconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(elapsed) => elapsed.as_secs() as i64,
            Err(error) => -(error.duration().as_secs() as i64),
        };
        Self::at(seconds)
    }

    pub fn at(seconds: i64) -> Self {
        let mut parts = BrokenDown {
            second: 0,
            minute: 0,
            hour: 0,
            day: 1,
            month: 0,
            year: 70,
            week_day: 4,
            year_day: 0,
            daylight: 0,
            offset: 0,
            zone: 0,
        };
        // SAFETY: both pointers come from live references of the C types, and
        // a failed call leaves `parts` as the epoch.
        unsafe {
            localtime_r(&seconds, &mut parts);
        }
        Self { seconds, parts }
    }

    /// Seconds since 1970 in UTC.
    pub fn seconds(&self) -> i64 {
        self.seconds
    }

    fn date(&self, separator: &str) -> String {
        format!(
            "{:04}{separator}{:02}{separator}{:02}",
            i64::from(self.parts.year) + 1900,
            self.parts.month + 1,
            self.parts.day
        )
    }

    fn time(&self, separator: &str) -> String {
        format!(
            "{:02}{separator}{:02}{separator}{:02}",
            self.parts.hour, self.parts.minute, self.parts.second
        )
    }

    /// `20261222-172530`, for file names.
    pub fn stamp(&self) -> String {
        format!("{}-{}", self.date(""), self.time(""))
    }

    /// `2026-12-22 17:25:30`
    pub fn readable(&self) -> String {
        format!("{} {}", self.date("-"), self.time(":"))
    }

    /// `2026-12-22T17:25:30-0700`
    pub fn iso(&self) -> String {
        let sign = if self.parts.offset < 0 { '-' } else { '+' };
        let minutes = self.parts.offset.abs() / 60;
        format!(
            "{}T{}{sign}{:02}{:02}",
            self.date("-"),
            self.time(":"),
            minutes / 60,
            minutes % 60
        )
    }
}

/// The first second of a `YYYY-MM-DD` day in UTC.
pub fn day_start(text: &str) -> Option<i64> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<i64>().ok()?;
    let day = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let length = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day < 1 || day > length {
        return None;
    }
    // Counting years from March puts the leap day last.
    let shifted = if month <= 2 { year - 1 } else { year };
    let from_march = (month + 9) % 12;
    let day_of_year = (153 * from_march + 2) / 5 + day - 1;
    let days = 365 * shifted + shifted / 4 - shifted / 100 + shifted / 400 + day_of_year - 719_468;
    Some(days * 86_400)
}

/// The last second of a `YYYY-MM-DD` day in UTC.
pub fn day_end(text: &str) -> Option<i64> {
    Some(day_start(text)? + 86_399)
}
