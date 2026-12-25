//! Numbers and times as text.

use std::time::SystemTime;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

/// Now, in the phone's time zone. Pictures and tests fix it.
pub fn now() -> Zoned {
    #[cfg(any(test, not(target_os = "android")))]
    if let Some(fixed) = FIXED.get() {
        return fixed.clone();
    }
    Zoned::now()
}

#[cfg(any(test, not(target_os = "android")))]
static FIXED: std::sync::OnceLock<Zoned> = std::sync::OnceLock::new();

/// Stops the clock, so a picture does not change from one run to the next.
#[cfg(any(test, not(target_os = "android")))]
pub fn fix_now(now: Zoned) {
    FIXED.set(now).ok();
}

pub fn bytes(bytes: i64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    match value >= 100. || unit == 0 {
        true => format!("{value:.0} {}", UNITS[unit]),
        false => format!("{value:.1} {}", UNITS[unit]),
    }
}

/// The two largest units: "45 s", "12 min", "1 h 12 min", "3 d 4 h".
pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86400);
    let two = |a: i64, first: &str, b: i64, second: &str| match b {
        0 => format!("{a} {first}"),
        _ => format!("{a} {first} {b} {second}"),
    };
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, _) => format!("{minutes} min"),
        (0, _, _) => two(hours, "h", minutes % 60, "min"),
        _ => two(days, "d", hours % 24, "h"),
    }
}

/// How long ago: "now", "5 min ago", "yesterday", then a date.
pub fn ago(time: Timestamp) -> String {
    let now = now();
    let seconds = now.timestamp().as_second() - time.as_second();
    let day = time.to_zoned(now.time_zone().clone()).date();
    match seconds {
        i64::MIN..0 => ahead(-seconds, day),
        0..60 => "now".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => self::day(day),
    }
}

fn ahead(seconds: i64, day: Date) -> String {
    match seconds {
        ..60 => "now".to_owned(),
        60..3600 => format!("in {} min", seconds / 60),
        3600..86400 => format!("in {} h", seconds / 3600),
        _ => self::day(day),
    }
}

pub fn system_ago(time: SystemTime) -> String {
    Timestamp::try_from(time).map(ago).unwrap_or_default()
}

/// "Today", "Yesterday", "Tomorrow", or the date.
pub fn day(day: Date) -> String {
    let today = now().date();
    let apart = day
        .since(today)
        .ok()
        .and_then(|span| i64::from(span.get_days()).into())
        .unwrap_or(i64::MAX);
    match apart {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        _ if day.year() == today.year() => day.strftime("%a, %b %-d").to_string(),
        _ => day.strftime("%b %-d, %Y").to_string(),
    }
}

pub fn date(day: Date) -> String {
    day.strftime("%b %-d, %Y").to_string()
}

/// A moment a server sent, in the phone's time zone. Servers send year 1 for "never".
pub fn parse_time(text: &str) -> Option<Zoned> {
    let text = text.trim();
    let zone = now().time_zone().clone();
    let time = match text.parse::<Timestamp>() {
        Ok(time) => time.to_zoned(zone),
        // Without an offset the servers mean UTC.
        Err(_) => match text.parse::<jiff::civil::DateTime>() {
            Ok(time) => time.to_zoned(TimeZone::UTC).ok()?.with_time_zone(zone),
            Err(_) => return None,
        },
    };
    (time.year() > 1900).then_some(time)
}

/// "20:05"
pub fn clock(time: &Zoned) -> String {
    time.strftime("%H:%M").to_string()
}

/// "1 movie", "3 movies".
pub fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{} {many}", grouped(number as i64)),
    }
}

/// "12 345"
pub fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut text = String::new();
    if number < 0 {
        text.push('-');
    }
    for (index, digit) in digits.char_indices() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            // A narrow space that does not break.
            text.push('\u{202f}');
        }
        text.push(digit);
    }
    text
}

/// Lowercase without accents, for searching.
pub fn folded(text: &str) -> String {
    use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};
    text.nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Parts that are there, with a dot between them.
pub fn joined(parts: impl IntoIterator<Item = String>) -> String {
    let mut text = String::new();
    for part in parts {
        if part.trim().is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(&part);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_durations() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(-5), "0 B");
        assert_eq!(bytes(1_610_612_736), "1.5 GB");
        assert_eq!(duration(-1), "0 s");
        assert_eq!(duration(4320), "1 h 12 min");
        assert_eq!(duration(266_400), "3 d 2 h");
        assert_eq!(grouped(1_234_567), "1\u{202f}234\u{202f}567");
    }

    #[test]
    fn a_missing_date_is_no_date() {
        assert!(parse_time("0001-01-01T00:00:00Z").is_none());
        assert!(parse_time("").is_none());
        assert!(parse_time("2026-12-25T10:00:00Z").is_some());
        assert!(parse_time("2026-12-25T10:00:00").is_some());
    }

    #[test]
    fn search_ignores_accents_and_case() {
        assert_eq!(folded("Amélie É"), "amelie e");
    }
}
