//! "Today", "Yesterday" or a date, from what the engine stores: SQLite's
//! `YYYY-MM-DD HH:MM:SS` (UTC) or ISO 8601, in this computer's time.
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

fn parse(raw: &str) -> Option<OffsetDateTime> {
    let raw = raw.trim();
    OffsetDateTime::parse(raw, &Rfc3339).ok().or_else(|| {
        let (date, time) = raw.split_once(' ')?;
        OffsetDateTime::parse(&format!("{date}T{time}Z"), &Rfc3339).ok()
    })
}

pub(super) fn label(raw: &str) -> Option<String> {
    let local = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    label_at(raw, OffsetDateTime::now_utc().to_offset(local))
}

fn label_at(raw: &str, now: OffsetDateTime) -> Option<String> {
    let then = parse(raw)?.to_offset(now.offset());
    Some(match (now.date() - then.date()).whole_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let month = then.month().to_string();
            let short = month.get(..3).unwrap_or(&month);
            if then.year() == now.year() {
                format!("{short} {}", then.day())
            } else {
                format!("{short} {}, {}", then.day(), then.year())
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{label_at, parse};

    #[test]
    fn both_stored_forms_read_as_days() {
        let now = parse("2026-12-23 14:00:00").unwrap();
        assert_eq!(
            label_at("2026-12-23 01:00:00", now).as_deref(),
            Some("Today")
        );
        assert_eq!(
            label_at("2026-12-22T23:00:00Z", now).as_deref(),
            Some("Yesterday")
        );
        assert_eq!(
            label_at("2026-09-01 10:00:00", now).as_deref(),
            Some("Sep 1")
        );
        assert_eq!(
            label_at("2025-01-31T10:00:00+00:00", now).as_deref(),
            Some("Jan 31, 2025")
        );
        assert_eq!(label_at("", now), None);
    }
}
