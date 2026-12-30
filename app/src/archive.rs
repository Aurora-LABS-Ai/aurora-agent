//! Archived chats: what the list at the bottom of the rail holds, how long each
//! has left, and a chat written out as Markdown (`LeftRail.tsx`,
//! `render_thread_markdown`). The engine removes an archived chat after 15 days.

use aurora_chat_model::{ChatSummary, Item, Transcript};
use chrono::{DateTime, Utc};
use serde_json::Value;

/// Must match the engine's `ARCHIVE_RETENTION_DAYS`.
const RETENTION_DAYS: i64 = 15;

#[derive(Clone, Debug, PartialEq)]
pub struct Archived {
    pub chat: ChatSummary,
    /// When it was archived, RFC 3339.
    pub at: String,
}

/// What the list needs from `thread_list_summaries` besides the chats.
#[derive(Debug, Default)]
pub struct Marks {
    pub pinned: Vec<String>,
    pub archived: Vec<Archived>,
    /// `(chat, "provider:model")` for chats that have a model of their own.
    pub models: Vec<(String, String)>,
    /// Aurora Chat: the chats started in deep research.
    pub deep: Vec<String>,
}

pub fn sort_summaries(summaries: &[Value]) -> Marks {
    let text = |chat: &Value, key: &str| chat[key].as_str().unwrap_or_default().to_string();
    let mut marks = Marks::default();
    for chat in summaries {
        if let Some(model) = chat["model"].as_str() {
            marks.models.push((text(chat, "id"), model.to_string()));
        }
        if chat["deepResearch"].as_bool() == Some(true) {
            marks.deep.push(text(chat, "id"));
        }
        let at = text(chat, "archivedAt");
        if at.is_empty() {
            if chat["pinned"].as_bool() == Some(true) {
                marks.pinned.push(text(chat, "id"));
            }
        } else {
            marks.archived.push(Archived {
                chat: ChatSummary {
                    id: text(chat, "id"),
                    title: text(chat, "title"),
                    updated_at: text(chat, "updatedAt"),
                },
                at,
            });
        }
    }
    marks
}

/// "deletes in 12d", or "deletes today".
pub fn time_left(at: &str, now: DateTime<Utc>) -> String {
    let left = DateTime::parse_from_rfc3339(at).map_or(RETENTION_DAYS, |at| {
        RETENTION_DAYS - (now - at.with_timezone(&Utc)).num_days()
    });
    if left <= 0 {
        "deletes today".into()
    } else {
        format!("deletes in {left}d")
    }
}

/// The words of both sides, without tool calls and thinking.
pub fn markdown(transcript: &Transcript) -> String {
    let title = transcript.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = if title.is_empty() { "Chat" } else { &title };
    let mut out = format!("# {title}\n");
    for item in &transcript.items {
        let (who, words) = match item {
            Item::User { text, .. } => ("You", text),
            Item::Assistant { markdown, .. } => ("Aurora", markdown),
            _ => continue,
        };
        if words.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {who}\n\n{}\n", words.trim()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn archived_chats_are_taken_out_of_the_pinned_ones() {
        let marks = sort_summaries(&[
            json!({"id": "a", "pinned": true, "model": "p:m"}),
            json!({"id": "b", "pinned": true, "title": "old", "archivedAt": "2026-12-01T00:00:00Z"}),
            json!({"id": "c"}),
        ]);
        assert_eq!(marks.pinned, ["a"]);
        assert_eq!(marks.archived.len(), 1);
        assert_eq!(marks.archived[0].chat.title, "old");
        assert_eq!(marks.models, [("a".to_string(), "p:m".to_string())]);
    }

    #[test]
    fn fifteen_days_and_then_today() {
        let now = DateTime::parse_from_rfc3339("2026-12-16T12:00:00Z").unwrap().with_timezone(&Utc);
        assert_eq!(time_left("2026-12-16T00:00:00Z", now), "deletes in 15d");
        assert_eq!(time_left("2026-12-04T00:00:00Z", now), "deletes in 3d");
        assert_eq!(time_left("2026-01-01T00:00:00Z", now), "deletes today");
    }

    #[test]
    fn markdown_holds_the_words_only() {
        let chat = Transcript {
            chat_id: "c".into(),
            title: "  A\n chat ".into(),
            items: vec![
                crate::sample::said("u", "why?"),
                Item::Assistant { id: "a".into(), markdown: "because".into() },
            ],
        };
        assert_eq!(markdown(&chat), "# A chat\n\n## You\n\nwhy?\n\n## Aurora\n\nbecause\n");
    }
}
