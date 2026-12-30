//! The date the model is told.
//!
//! The system prompt has to be the same bytes for a conversation's whole life:
//! it leads the provider's cache, and Claude's newer models bind every thought
//! to it. With today's date in it, each conversation still in use at midnight
//! UTC was billed again from its first token, and on 2026-12-29 at 06:00 in
//! Alvan's morning Claude Opus 5.6 refused one outright ("The `system` prompt
//! differs from the one this block was created with").
//!
//! So the prompt keeps the day the conversation began, and a message sent on
//! another day says the real one itself, where it is saved and never changes.

use chrono::{DateTime, NaiveDate, Utc};

/// When a conversation began, epoch ms: its first message, or the date on its
/// record if that is older (a summary replaces the first messages; a copy of a
/// conversation has a new record and the old messages). `None` for a new one.
#[must_use]
pub fn began(first_message_ms: Option<i64>, recorded: &str) -> Option<i64> {
    let first = first_message_ms.filter(|ms| *ms > 0)?;
    let recorded = DateTime::parse_from_rfc3339(recorded).ok().map(|at| at.timestamp_millis());
    Some(recorded.map_or(first, |recorded| recorded.min(first)))
}

fn day_of(began_ms: Option<i64>) -> NaiveDate {
    began_ms
        .and_then(DateTime::<Utc>::from_timestamp_millis)
        .unwrap_or_else(Utc::now)
        .date_naive()
}

/// The date in the system prompt, `YYYY-MM-DD`: the day the conversation began,
/// in UTC as it was always written, so conversations from before keep theirs.
#[must_use]
pub fn in_prompt(began_ms: Option<i64>) -> String {
    day_of(began_ms).to_string()
}

/// What a message says when the person's own date is not the prompt's.
#[must_use]
pub fn note(began_ms: Option<i64>, today: NaiveDate) -> Option<String> {
    (day_of(began_ms) != today).then(|| {
        format!(
            "<current_date>\nToday is {today}. The date in your instructions is the day this \
             conversation began.\n</current_date>"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(at: &str) -> i64 {
        DateTime::parse_from_rfc3339(at).expect("a time").timestamp_millis()
    }

    #[test]
    fn the_prompt_keeps_the_day_the_conversation_began() {
        // The conversation Claude refused: begun 23:31 UTC, answered after midnight.
        let start = began(Some(ms("2026-12-28T23:31:43Z")), "2026-12-28T23:31:43.130974+00:00");
        assert_eq!(in_prompt(start), "2026-12-28");
        let next_day = NaiveDate::from_ymd_opt(2026, 12, 29).expect("a day");
        assert!(note(start, next_day).expect("it says so").contains("Today is 2026-12-29."));
        assert_eq!(note(start, next_day.pred_opt().expect("a day")), None);
    }

    #[test]
    fn a_summary_or_a_copy_does_not_move_the_day() {
        // Summarised today: the first message left is new, the record is not.
        let start = began(Some(ms("2026-12-29T09:00:00Z")), "2026-12-20T10:00:00+00:00");
        assert_eq!(in_prompt(start), "2026-12-20");
        // Copied today: the record is new, the first message is not.
        let start = began(Some(ms("2026-12-20T10:00:00Z")), "2026-12-29T09:00:00+00:00");
        assert_eq!(in_prompt(start), "2026-12-20");
        // A record that cannot be read leaves the message's own day.
        assert_eq!(in_prompt(began(Some(ms("2026-12-20T10:00:00Z")), "")), "2026-12-20");
    }

    #[test]
    fn a_new_conversation_begins_today() {
        assert_eq!(began(None, "2026-12-20T10:00:00+00:00"), None);
        assert_eq!(in_prompt(None), Utc::now().date_naive().to_string());
        assert_eq!(note(None, Utc::now().date_naive()), None);
    }
}
