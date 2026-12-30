//! Times as traces write them.

use serde_json::Value;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A time in milliseconds since 1970. It is either a number of seconds since 1970 or a text such as
/// `2026-01-31T12:00:00.5Z`. A text without a time zone is read as UTC.
pub(crate) fn millis(value: &Value) -> Option<i64> {
    match value {
        #[allow(clippy::cast_possible_truncation)]
        Value::Number(seconds) => {
            let ms = seconds.as_f64()? * 1000.0;
            // Up to the year 9999.
            (0.0..253_402_300_800_000.0)
                .contains(&ms)
                .then(|| ms.round() as i64)
        }
        Value::String(text) => from_text(text),
        _ => None,
    }
}

fn from_text(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once(['T', ' '])?;
    let mut parts = date.splitn(3, '-');
    let [year, month, day] = [parts.next()?, parts.next()?, parts.next()?].map(number);
    let (year, month, day) = (year?, month?, day?);
    if year > 9999 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let zone = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(zone);
    let offset = match zone {
        "" | "Z" | "z" => 0,
        _ => {
            let (hours, minutes) = zone[1..]
                .split_once(':')
                .or_else(|| zone[1..].split_at_checked(2))?;
            let ms = (number(hours)? * 60
                + number(if minutes.is_empty() { "0" } else { minutes })?)
                * 60_000;
            if zone.starts_with('-') {
                -ms
            } else {
                ms
            }
        }
    };
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let mut parts = clock.splitn(3, ':');
    let (hour, minute) = (number(parts.next()?)?, number(parts.next()?)?);
    let second = parts.next().map_or(Some(0), number)?;
    if hour > 24 || minute > 59 || second > 60 {
        return None;
    }
    number(fraction)?;
    let thousandths = number(&format!("{fraction:0<3}")[..3])?;
    let in_day = ((hour * 60 + minute) * 60 + second) * 1000 + thousandths;
    Some(days_since_1970(year, month, day) * DAY_MS + in_day - offset)
}

/// A number without a sign.
fn number(digits: &str) -> Option<i64> {
    let plain = (1..=18).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| digits.parse().ok()).flatten()
}

/// Counts years from March, so that a leap day is the last day of its year.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month > 2 { year } else { year - 1 };
    let months_since_march = (month + 9) % 12;
    let day_of_year = (153 * months_since_march + 2) / 5 + day - 1;
    365 * year + year / 4 - year / 100 + year / 400 + day_of_year - 719_468
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::millis;

    #[test]
    fn times_in_all_the_forms_that_harnesses_write() {
        for (value, expected) in [
            (json!("1970-01-01T00:00:00Z"), Some(0)),
            (json!("2026-10-30T18:00:02Z"), Some(1_793_383_202_000)),
            (
                json!("2024-02-29T23:59:59.25+02:00"),
                Some(1_709_243_999_250),
            ),
            (json!("2024-02-29 21:59:59.250999"), Some(1_709_243_999_250)),
            (json!("2024-02-29T16:29:59-0530"), Some(1_709_243_999_000)),
            (json!(1_709_243_999.25), Some(1_709_243_999_250)),
            (json!("2024-02-29"), None),
            (json!("2024-02-29T24:00:00Z"), Some(1_709_251_200_000)),
            (json!("2024-02-29T25:00:00Z"), None),
            (json!("2024-02-29T23:60:00Z"), None),
            (json!("2024-02-29T23:59:61Z"), None),
            (json!("2024-13-01T00:00:00Z"), None),
            (json!("yesterday T 1:2"), None),
            (json!("2024-02-29T1é:00"), None),
            (json!(-1), None),
            (json!(1e300), None),
            (json!(null), None),
        ] {
            assert_eq!(millis(&value), expected, "{value}");
        }
    }
}
