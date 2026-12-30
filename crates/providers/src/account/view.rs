//! What an account card says once its figures are read, and the small sums
//! behind it. One shape for every provider, so there is one card. Plain Rust.

use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};

#[derive(Debug, Default, PartialEq)]
pub struct View {
    /// The plan's name, beside the provider's.
    pub plan: Option<String>,
    /// Words the person has to act on or know, with how loud they are.
    pub badge: Option<(&'static str, Tone)>,
    pub subtitle: String,
    pub meters: Vec<Meter>,
    pub tiles: Vec<Tile>,
    pub notes: Vec<String>,
    pub footer: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Warning,
}

/// A window of a plan: how much is gone. `used` is `None` for a line with no
/// limit to measure against (a coupon).
#[derive(Debug, PartialEq)]
pub struct Meter {
    pub label: String,
    pub used: Option<f32>,
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub label: String,
    pub value: String,
    pub sub: String,
}

/// How full a meter is, as a colour: past 90% is danger, past 70% a warning.
#[derive(Debug, PartialEq, Eq)]
pub enum Level {
    Ordinary,
    High,
    Full,
}

pub fn level(used: f32) -> Level {
    if used > 0.9 {
        Level::Full
    } else if used > 0.7 {
        Level::High
    } else {
        Level::Ordinary
    }
}

/// `2d 4h`, `3h 56m`, `5m`; never less than a minute.
pub fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let (days, hours, minutes) = (s / 86_400, (s % 86_400) / 3_600, (s % 3_600) / 60);
    match (days, hours) {
        (0, 0) => format!("{}m", minutes.max(1)),
        (0, h) if minutes > 0 => format!("{h}h {minutes}m"),
        (0, h) => format!("{h}h"),
        (d, 0) => format!("{d}d"),
        (d, h) => format!("{d}d {h}h"),
    }
}

/// How long ago: `12s`, `3m`, `5h`, `2d`; a clock ahead of ours says `now`.
pub fn ago(then_ms: i64, now_ms: i64) -> String {
    let diff = now_ms - then_ms;
    if diff < 0 {
        return "now".into();
    }
    let s = diff / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3_599 => format!("{}m", s / 60),
        3_600..=86_399 => format!("{}h", s / 3_600),
        _ => format!("{}d", s / 86_400),
    }
}

/// DeepSeek charges double 01:00–04:00 and 06:00–10:00 UTC on weekdays.
const PEAK_HOURS_UTC: [(u32, u32); 2] = [(1, 4), (6, 10)];

fn is_peak(at: DateTime<Utc>) -> bool {
    at.weekday().number_from_monday() <= 5
        && PEAK_HOURS_UTC
            .iter()
            .any(|(from, to)| at.hour() >= *from && at.hour() < *to)
}

/// Whether the dear rate is running, and in how many seconds that changes.
pub fn rate_window(now: DateTime<Utc>) -> (bool, i64) {
    let peak = is_peak(now);
    let midnight =
        Utc.from_utc_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default());
    for day in 0..=8 {
        for hour in [0, 1, 4, 6, 10] {
            let at = midnight + Duration::days(day) + Duration::hours(hour);
            if at > now && is_peak(at) != peak {
                return (peak, (at - now).num_seconds());
            }
        }
    }
    (peak, 86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        // December 2026: the 21st is a Monday.
        Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .single()
            .unwrap_or_default()
    }

    #[test]
    fn the_dear_hours_are_weekdays_only() {
        assert_eq!(rate_window(at(21, 2, 0)), (true, 2 * 3600));
        assert_eq!(rate_window(at(21, 5, 30)), (false, 1800));
        // Friday after the last peak: quiet until Monday 01:00.
        assert_eq!(rate_window(at(25, 10, 0)), (false, (14 + 48 + 1) * 3600));
    }

    #[test]
    fn times_read_like_todays() {
        assert_eq!(duration(30), "1m");
        assert_eq!(duration(3 * 3600 + 56 * 60), "3h 56m");
        assert_eq!(duration(2 * 86_400 + 4 * 3600), "2d 4h");
        assert_eq!(ago(10_000, 70_000), "1m");
        assert_eq!(ago(70_000, 10_000), "now");
    }

    #[test]
    fn a_meter_turns_loud_past_seventy_and_ninety() {
        assert_eq!(level(0.7), Level::Ordinary);
        assert_eq!(level(0.71), Level::High);
        assert_eq!(level(0.91), Level::Full);
    }
}
