//! Aurora Chat's list: no projects, so chats are grouped by when
//! (`lib/thread/chat-day-groups.ts`). Pinned ones are on top and not listed
//! twice. A search opens folded groups.

use std::collections::HashSet;

use aurora_chat_model::ChatSummary;
use chrono::{DateTime, Local, NaiveDate, TimeZone};

#[derive(Clone, Debug, PartialEq)]
pub struct ChatRow {
    pub chat: ChatSummary,
    pub pinned: bool,
}

/// One line of the list, all of one height.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// "Pinned", "Today" and so on; a click folds it.
    Group { id: &'static str, label: &'static str, open: bool },
    Chat(ChatRow),
    /// "No chats yet."
    Note(&'static str),
}

const GROUPS: [(&str, &str); 7] = [
    ("pinned", "Pinned"),
    ("today", "Today"),
    ("yesterday", "Yesterday"),
    ("week", "Previous 7 days"),
    ("month", "Previous 30 days"),
    ("older", "Older"),
    ("undated", "Undated"),
];

/// By the reader's local days, not spans of 24 hours.
fn day_group(updated_at: &str, today: NaiveDate, zone: &impl TimeZone) -> usize {
    let Ok(then) = DateTime::parse_from_rfc3339(updated_at) else {
        // A chat nothing has been said in yet is today's; a broken stamp is not.
        return if updated_at.is_empty() { 1 } else { 6 };
    };
    match (today - then.with_timezone(zone).date_naive()).num_days() {
        ..=0 => 1,
        1 => 2,
        2..=7 => 3,
        8..=30 => 4,
        _ => 5,
    }
}

fn found(title: &str, words: &[String]) -> bool {
    let title = title.to_lowercase();
    words.iter().all(|word| title.contains(word))
}

fn grouped(
    chats: &[ChatRow],
    query: &str,
    folded: &HashSet<&'static str>,
    today: NaiveDate,
    zone: &impl TimeZone,
) -> Vec<Line> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut buckets: [Vec<&ChatRow>; 7] = Default::default();
    for row in chats.iter().filter(|r| found(&r.chat.title, &words)) {
        let at = if row.pinned { 0 } else { day_group(&row.chat.updated_at, today, zone) };
        buckets[at].push(row);
    }
    let mut out = Vec::new();
    for ((id, label), mut rows) in GROUPS.into_iter().zip(buckets) {
        if rows.is_empty() {
            continue;
        }
        // RFC 3339 from one writer sorts as text; an unwritten chat leads.
        rows.sort_by(|a, b| {
            let key = |r: &ChatRow| (r.chat.updated_at.is_empty(), r.chat.updated_at.clone());
            key(b).cmp(&key(a))
        });
        let open = !words.is_empty() || !folded.contains(id);
        out.push(Line::Group { id, label, open });
        if open {
            out.extend(rows.into_iter().map(|r| Line::Chat(r.clone())));
        }
    }
    if out.is_empty() {
        out.push(Line::Note(if words.is_empty() { "No chats yet." } else { "No chats match." }));
    }
    out
}

/// The list's lines for `query`, with `folded` group ids closed.
pub fn lines(chats: &[ChatRow], query: &str, folded: &HashSet<&'static str>) -> Vec<Line> {
    grouped(chats, query, folded, Local::now().date_naive(), &Local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn chat(title: &str, at: &str, pinned: bool) -> ChatRow {
        ChatRow {
            chat: ChatSummary { id: title.into(), title: title.into(), updated_at: at.into() },
            pinned,
        }
    }

    fn said(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| match line {
                Line::Group { label, open, .. } => format!("[{label}{}]", if *open { "" } else { " +" }),
                Line::Chat(row) => row.chat.title.clone(),
                Line::Note(note) => note.to_string(),
            })
            .collect()
    }

    #[test]
    fn chats_fall_under_the_readers_days() {
        // Six hours ahead: 19:00 UTC on the 22nd is already the 23rd.
        let zone = FixedOffset::east_opt(6 * 3600).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let chats = [
            chat("late night", "2026-12-22T19:00:00Z", false),
            chat("yesterday", "2026-12-22T10:00:00Z", false),
            chat("new", "", false),
            chat("last week", "2026-12-18T10:00:00Z", false),
            chat("old", "2026-01-01T10:00:00Z", false),
            chat("kept", "2026-01-01T10:00:00Z", true),
            chat("broken", "soon", false),
        ];
        let folded = HashSet::from(["older"]);
        assert_eq!(
            said(&grouped(&chats, "", &folded, today, &zone)),
            ["[Pinned]", "kept", "[Today]", "new", "late night", "[Yesterday]", "yesterday",
             "[Previous 7 days]", "last week", "[Older +]", "[Undated]", "broken"]
        );
        assert_eq!(said(&grouped(&chats, "OLD", &folded, today, &zone)), ["[Older]", "old"]);
        assert_eq!(said(&grouped(&chats, "zzz", &folded, today, &zone)), ["No chats match."]);
        assert_eq!(said(&grouped(&[], "", &folded, today, &zone)), ["No chats yet."]);
    }
}
