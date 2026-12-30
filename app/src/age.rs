//! When a chat last moved, said as today's rail says it: "now", "5m", "3h",
//! "2d", then the date.

use chrono::{DateTime, Local, Utc};

/// `None` when the stamp is missing or unreadable.
pub fn compact(stamp: &str, now: DateTime<Utc>) -> Option<String> {
    let then = DateTime::parse_from_rfc3339(stamp).ok()?.with_timezone(&Utc);
    let minutes = (now - then).num_minutes();
    Some(match minutes {
        i64::MIN..=0 => "now".to_string(),
        1..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h", minutes / 60),
        1440..=10079 => format!("{}d", minutes / 1440),
        _ => then.with_timezone(&Local).format("%b %-d").to_string(),
    })
}

/// Untouched for 30 days or more: the project row recedes.
pub fn is_stale(stamp: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(stamp)
        .is_ok_and(|then| (now - then.with_timezone(&Utc)).num_days() >= 30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_hours_days() {
        let now = DateTime::parse_from_rfc3339("2026-03-10T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let at = |stamp: &str| compact(stamp, now);
        assert_eq!(at("2026-03-10T11:59:40Z").as_deref(), Some("now"));
        assert_eq!(at("2026-03-10T11:55:00Z").as_deref(), Some("5m"));
        assert_eq!(at("2026-03-10T09:00:00Z").as_deref(), Some("3h"));
        assert_eq!(at("2026-03-08T12:00:00Z").as_deref(), Some("2d"));
        assert_eq!(at(""), None);
        assert!(is_stale("2026-01-01T00:00:00Z", now));
    }
}
