//! The time of day as text.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{BundleError, Result};
use crate::files::MANIFEST;

/// The time now in UTC, such as `2026-01-31T08:05:09+00:00`.
pub(crate) fn now() -> String {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    utc(since.map_or(0, |elapsed| elapsed.as_secs()))
}

fn utc(seconds: u64) -> String {
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    // Counting from the 1st of March puts the leap day at the end of a year.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month <= 2);
    let (hour, minute, second) = (second / 3_600, second / 60 % 60, second % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+00:00")
}

/// How many seconds have passed since a time in ISO 8601, such as the ones that `now` returns.
pub(crate) fn age_s(created_at: &str) -> Result<f64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_or(0.0, |elapsed| elapsed.as_secs_f64());
    let created = seconds(created_at).ok_or_else(|| {
        let problem = "created_at is not a time such as 2026-01-31T08:05:09+00:00";
        BundleError::unreadable(MANIFEST, problem)
    })?;
    Ok(now - created)
}

/// Reads a date and a time with its distance to UTC, as seconds since 1970.
fn seconds(text: &str) -> Option<f64> {
    let (date, time) = text.split_once(['T', ' '])?;
    let [year, month, day] = numbers(date, '-')?;
    let (time, east) = match time.strip_suffix('Z') {
        Some(time) => (time, 0),
        None => {
            let (time, zone) = time.split_at_checked(time.find(['+', '-'])?)?;
            let [hours, minutes] = numbers(&zone[1..], ':')?;
            let distance = hours * 3_600 + minutes * 60;
            (
                time,
                if zone.starts_with('-') {
                    -distance
                } else {
                    distance
                },
            )
        }
    };
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let [hour, minute, second] = numbers(time, ':')?;
    let fraction: f64 = format!("0.{fraction}").parse().ok()?;
    let in_range = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second);
    if !in_range {
        return None;
    }
    // The reverse of `utc`.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
    let month = (month + 9) % 12;
    let day = (153 * month + 2) / 5 + day - 1 + year * 365 + year / 4 - year / 100;
    let days = era * 146_097 + day - 719_468;
    let whole = days * 86_400 + hour * 3_600 + minute * 60 + second - east;
    Some(whole as f64 + fraction)
}

/// Reads numbers that a sign separates, if there are exactly as many as asked for.
fn numbers<const N: usize>(text: &str, between: char) -> Option<[i64; N]> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let parts: Option<Vec<i64>> = text
        .split(between)
        .map(|part| {
            part.parse()
                .ok()
                .filter(|_| digits(part) && part.len() <= 4)
        })
        .collect();
    parts?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::{seconds, utc};

    /// The expected texts were written by Python's `datetime`.
    #[test]
    fn seconds_become_dates() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00+00:00"),
            (951_782_399, "2000-02-28T23:59:59+00:00"),
            (951_782_400, "2000-02-29T00:00:00+00:00"),
            (951_868_800, "2000-03-01T00:00:00+00:00"),
            (1_735_689_599, "2024-12-31T23:59:59+00:00"),
            (1_798_610_709, "2026-12-30T06:05:09+00:00"),
            (4_107_542_400, "2100-03-01T00:00:00+00:00"),
        ] {
            assert_eq!(utc(seconds), text);
            assert_eq!(super::seconds(text), Some(seconds as f64));
        }
    }

    /// The expected numbers were written by Python's `datetime`.
    #[test]
    fn dates_become_seconds() {
        for (text, expected) in [
            ("2026-12-30T06:05:09.250000+00:00", Some(1_798_610_709.25)),
            ("2026-12-30T08:05:09+02:00", Some(1_798_610_709.0)),
            ("2026-12-29T21:35:09-08:30", Some(1_798_610_709.0)),
            ("2026-12-30T06:05:09Z", Some(1_798_610_709.0)),
            ("1969-12-31T23:59:59+00:00", Some(-1.0)),
            ("2026-12-30T06:05:09", None),
            ("2026-13-30T06:05:09Z", None),
            ("2026-12-30", None),
            ("2026-12-30T25:05:09Z", None),
            ("yesterday", None),
            ("", None),
            ("2026-12-30T06:05:09+", None),
            ("2026-12-30T06:05:+9Z", None),
        ] {
            assert_eq!(seconds(text), expected, "{text}");
        }
    }

    #[test]
    fn every_day_is_read_back() {
        for day in 0..60_000 {
            let start = day * 86_400 + 45_296;
            assert_eq!(seconds(&utc(start)), Some(start as f64));
        }
    }
}
