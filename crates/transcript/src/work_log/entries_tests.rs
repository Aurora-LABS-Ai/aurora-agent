//! A turn fed item by item: no row ever changes side against the split rule,
//! and the live list ends as the reopened chat.

use std::collections::HashMap;
use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus};

use super::*;

fn user(id: &str, started: Option<i64>, ended: Option<i64>) -> Item {
    Item::User {
        id: id.into(),
        text: "do it".into(),
        started_at: started,
        ended_at: ended,
        pictures: Vec::new(),
    }
}

fn thought(id: &str) -> Item {
    Item::Thinking {
        id: id.into(),
        text: "hm".into(),
        started_at: None,
        duration_ms: None,
    }
}

fn words(id: &str, text: &str) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: text.into(),
    }
}

fn tool(id: &str, name: &str, args: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: args.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    }
}

/// A turn with narration, a question, a long report, a chapter and canvases.
fn turn() -> Vec<Item> {
    vec![
        user("u1", Some(1), None),
        thought("th1"),
        tool("c1", "file_read", "{\"path\":\"a.rs\"}"),
        words("n1", "Checking the next one."),
        tool("ch", "chapter", "{\"title\":\"Second part\"}"),
        tool("c2", "shell_execute", "{}"),
        words("filler", "..."),
        tool("list", "TaskList", "{}"),
        words("ask", "Which one?"),
        tool("q", "ask_question", "{}"),
        thought("th2"),
        tool("c3", "grep", "{}"),
        words("report", &"r".repeat(700)),
        tool("c4", "file_edit", "{}"),
        tool(
            "art",
            "present_artifact",
            "{\"artifactKind\":\"react\",\"artifactPlacement\":\"inline\"}",
        ),
        tool("c5", "file_edit", "{}"),
        words("end", "Done."),
    ]
}

/// The card each row is in, by the card's key; `out` for a plain row.
fn places(entries: &[Entry]) -> HashMap<String, String> {
    let mut at = HashMap::new();
    for entry in entries {
        match entry {
            Entry::Card { key, work, .. } => {
                for row in work {
                    at.insert(row.id().to_string(), key.clone());
                }
            }
            Entry::Row(row) => {
                at.insert(row.id().to_string(), "out".into());
            }
            _ => {}
        }
    }
    at
}

/// A card's key stays while its run grows, so compare rows by their calls too.
fn outline(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::User { id, .. } => id.clone(),
            Entry::Card { work, .. } => format!(
                "[{}]",
                work.iter().map(Row::id).collect::<Vec<_>>().join(" ")
            ),
            Entry::Row(row) => row.id().to_string(),
            Entry::Error { .. } => "error".into(),
            Entry::Section { id, rows, .. } => format!(
                "{id}{{{}}}",
                rows.iter().map(Row::id).collect::<Vec<_>>().join(" ")
            ),
            Entry::Waiting => "waiting".into(),
        })
        .collect()
}

#[test]
fn no_row_leaves_its_card_and_none_settled_outside_goes_in() {
    let items = turn();
    let mut before: HashMap<String, String> = HashMap::new();
    for n in 1..=items.len() {
        let now = entries(&items[..n], true, true);
        let after = places(&now);
        // Rows after the newest step are still undecided.
        let steps: Vec<&str> = now
            .iter()
            .flat_map(|e| match e {
                Entry::Card { work, .. } => work.iter().map(Row::id).collect(),
                Entry::Row(row) => vec![row.id()],
                _ => vec![],
            })
            .collect();
        let settled = steps
            .iter()
            .rposition(|id| before.get(*id).is_some_and(|p| p != "out"))
            .unwrap_or(0);
        for (id, side) in &before {
            let order = steps.iter().position(|s| s == id);
            if side != "out" {
                assert_eq!(after.get(id), Some(side), "{id} left its card at {n}");
            } else if order.is_some_and(|o| o < settled) {
                assert_eq!(after[id], "out", "{id} moved after it was settled, at {n}");
            }
        }
        before = after;
    }
}

#[test]
fn the_live_turn_ends_as_the_reopened_chat() {
    let live = turn();
    let finished = entries(&live, false, true);
    let mut reopened = turn();
    reopened[0] = user("u1", Some(1), Some(9));
    assert_eq!(outline(&finished), outline(&entries(&reopened, false, true)));
    assert_eq!(
        outline(&finished),
        [
            "u1",
            "[th1 tools-c1 r-n1 ch tools-c2]".replace("r-n1", "n1").as_str(),
            "ask",
            "tools-q",
            "[th2 tools-c3]",
            "report",
            "[tools-c4]",
            "artifact-art",
            "[tools-c5]",
            "end",
        ]
    );
}

#[test]
fn a_message_typed_while_the_turn_runs_stays_inside_it() {
    let live = vec![
        user("u1", Some(1), None),
        tool("c1", "grep", "{}"),
        user("typed", Some(5), None),
        tool("c2", "grep", "{}"),
    ];
    assert_eq!(
        outline(&entries(&live, true, true)),
        ["u1", "[tools-c1 typed tools-c2]"]
    );
    // Reopened: the typed message has no times.
    let saved = vec![
        user("u1", Some(1), Some(9)),
        tool("c1", "grep", "{}"),
        user("typed", None, None),
        tool("c2", "grep", "{}"),
        user("u2", Some(10), Some(12)),
        tool("c3", "grep", "{}"),
    ];
    assert_eq!(
        outline(&entries(&saved, false, true)),
        ["u1", "[tools-c1 typed tools-c2]", "u2", "[tools-c3]"]
    );
    // Finished while it is still on screen: the typed message keeps its
    // start and has no end.
    let finished = vec![
        user("u1", Some(1), Some(9)),
        tool("c1", "grep", "{}"),
        user("typed", Some(5), None),
        tool("c2", "grep", "{}"),
    ];
    assert_eq!(
        outline(&entries(&finished, false, true)),
        ["u1", "[tools-c1 typed tools-c2]"]
    );
    // A chat from before turns were timed.
    let old = vec![
        user("u1", None, None),
        tool("c1", "grep", "{}"),
        user("u2", None, None),
        tool("c2", "grep", "{}"),
    ];
    assert_eq!(
        outline(&entries(&old, false, true)),
        ["u1", "[tools-c1]", "u2", "[tools-c2]"]
    );
}
