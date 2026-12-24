use std::time::{SystemTime, UNIX_EPOCH};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs() as i64)
        .unwrap_or(0)
}

pub fn from_parts(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted.rem_euclid(400);
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * DAY + hour * HOUR + minute * MINUTE + second
}

pub fn parse(text: &str) -> Option<i64> {
    let digits: String = text.chars().take(20).filter(char::is_ascii_digit).collect();
    if digits.len() < 14 {
        return None;
    }
    let part = |from: usize, to: usize| digits[from..to].parse::<i64>().ok();
    Some(from_parts(
        part(0, 4)?,
        part(4, 6)?,
        part(6, 8)?,
        part(8, 10)?,
        part(10, 12)?,
        part(12, 14)?,
    ))
}

pub fn length(seconds: i64) -> String {
    let minutes = seconds.max(0) / MINUTE;
    if minutes >= 60 {
        format!("{}h {:02}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

pub fn ago(time: i64) -> String {
    let passed = (now() - time).max(0);
    if passed < MINUTE {
        "Just now".into()
    } else if passed < HOUR {
        format!("{} min ago", passed / MINUTE)
    } else if passed < 2 * HOUR {
        "1 hour ago".into()
    } else if passed < DAY {
        format!("{} hours ago", passed / HOUR)
    } else if passed < 2 * DAY {
        "Yesterday".into()
    } else if passed < 60 * DAY {
        format!("{} days ago", passed / DAY)
    } else {
        format!("{} months ago", passed / (30 * DAY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_log_time_formats() {
        assert_eq!(parse("2026-12-23T21:32:36.793Z,1.79"), Some(1_798_061_556));
        assert_eq!(parse("20261223T213235Z_Player"), Some(1_798_061_555));
        assert_eq!(parse("not a time"), None);
        assert_eq!(from_parts(1970, 1, 1, 0, 0, 0), 0);
        assert_eq!(from_parts(2024, 2, 29, 0, 0, 0), 1_709_164_800);
    }

    #[test]
    fn describes_lengths() {
        assert_eq!(length(48 * 60 + 5), "48m");
        assert_eq!(length(2 * 3600 + 14 * 60), "2h 14m");
        assert_eq!(length(3600 + 9 * 60), "1h 09m");
    }
}
