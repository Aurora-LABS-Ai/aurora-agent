//! Live and reopened must give the same items: a turn's events are played,
//! the same turn is read as saved, and the two are compared.

use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item};
use serde_json::{json, Value};

use super::*;
use crate::live::Live;

/// What a window holds after the events: upserts replace by id.
fn window(events: Vec<ChatEvent>) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let id = |item: &Item| match item {
        Item::User { id, .. }
        | Item::Assistant { id, .. }
        | Item::Thinking { id, .. }
        | Item::Tool { id, .. }
        | Item::Event { id, .. }
        | Item::Request { id, .. } => id.clone(),
    };
    for event in events {
        match event {
            ChatEvent::ItemUpsert { item, .. } => match items.iter().position(|i| id(i) == id(&item)) {
                Some(at) => items[at] = item,
                None => items.push(item),
            },
            ChatEvent::TextDelta { item_id, text, .. } => {
                for item in items.iter_mut().filter(|i| id(i) == item_id) {
                    match item {
                        Item::Assistant { markdown, .. } => markdown.push_str(&text),
                        Item::Thinking { text: held, .. } => held.push_str(&text),
                        _ => panic!("text for something that holds none"),
                    }
                }
            }
            _ => {}
        }
    }
    items
}

/// Without the clocks, and what only a live turn has (command output).
fn timeless(mut items: Vec<Item>) -> Vec<Item> {
    for item in &mut items {
        match item {
            Item::User { started_at, ended_at, .. } => (*started_at, *ended_at) = (None, None),
            Item::Thinking { started_at, duration_ms, .. } => (*started_at, *duration_ms) = (None, None),
            Item::Request { ms, .. } => *ms = None,
            Item::Tool { call, .. } => {
                let call = Arc::make_mut(call);
                (call.started_ms, call.ended_ms) = (None, None);
                call.output = Arc::from("");
            }
            _ => {}
        }
    }
    items
}

#[test]
fn a_reopened_turn_has_the_same_items_ids_and_content() {
    let edit = json!({"path": "src/a.rs", "old_string": "a", "new_string": "b"});
    let result = r#"{"success":true,"linesAdded":1,"linesRemoved":1}"#;
    let run = json!({"name": "shell_execute", "arguments": {"command": "pnpm test"}});
    let steps: Vec<Value> = vec![
        json!({"type": "stream_attempt_started"}),
        json!({"type": "thinking", "text": "Let me"}),
        json!({"type": "thinking", "text": " look."}),
        json!({"type": "text_delta", "delta": "\n"}),
        json!({"type": "text_delta", "delta": "Changing it."}),
        json!({"type": "tool_use_delta", "id": "k1", "name": "file_edit", "arguments": "{\"path\""}),
        json!({"type": "tool_use_delta", "id": "k1", "name": "file_edit", "arguments": "{\"path\":\"src/a.rs\""}),
        json!({"type": "tool_use", "id": "k1", "name": "file_edit", "input": edit}),
        json!({"type": "tool_use", "id": "k2", "name": "call_tool", "input": run}),
        json!({"type": "usage", "output_tokens": 40}),
        json!({"type": "message_stop"}),
        json!({"type": "tool_execution_start", "id": "k1", "name": "file_edit", "input": edit}),
        json!({"type": "tool_execution_result", "id": "k1", "content": result, "is_error": false}),
        json!({"type": "tool_execution_result", "id": "k2", "content": "no such command", "is_error": true}),
        json!({"type": "queued_message_injected", "text": "also the docs", "origin": "user"}),
        json!({"type": "stream_attempt_started"}),
        json!({"type": "text_delta", "delta": "Done."}),
        json!({"type": "usage", "output_tokens": 3, "estimated": true}),
        json!({"type": "message_stop"}),
    ];
    let mut live = Live::default();
    let mut events = live.begin("turn", "c", "fix a", Vec::new(), 1, 1_000);
    for step in steps {
        events.extend(live.handle("agent_event", &json!({"turn_id": "turn", "event": step}), 2_000));
    }
    events.extend(live.handle("agent_turn_complete", &json!({"turn_id": "turn"}), 3_000));

    // The chat held one turn before this one.
    let saved: Vec<Message> = serde_json::from_value(json!([
        {"id": "u0", "role": "user", "content": "hello", "timestamp": "2026-12-23T00:00:00Z"},
        {"id": "u1", "role": "user", "content": "fix a", "timestamp": "2026-12-23T00:00:01Z"},
        {"id": "a1", "role": "assistant", "content": "Changing it.", "timestamp": "2026-12-23T00:00:02Z",
         "usage": {"input_tokens": 1, "output_tokens": 40}, "request_ms": 900,
         "tool_calls": [
            {"id": "k1", "name": "file_edit", "arguments": edit.to_string(), "result": result},
            {"id": "k2", "name": "shell_execute", "arguments": run["arguments"].to_string(), "result": "[error] no such command"}],
         "timeline": [
            {"kind": "thinking", "text": "Let me look.", "durationMs": 500},
            {"kind": "content", "text": "\nChanging it."},
            {"kind": "tool", "id": "k1"},
            {"kind": "tool", "id": "k2"},
            {"kind": "user_injection", "text": "also the docs"}]},
        {"id": "a2", "role": "assistant", "content": "Done.", "timestamp": "2026-12-23T00:00:03Z",
         "usage": {"input_tokens": 1, "output_tokens": 3, "estimated": true}, "request_ms": 400,
         "timeline": [{"kind": "content", "text": "Done."}]}
    ]))
    .expect("saved messages");

    let reopened: Vec<Item> = items(&saved).split_off(1);
    assert_eq!(timeless(window(events)), timeless(reopened.clone()));
    let Item::User { started_at, ended_at, .. } = &reopened[0] else { panic!("the user's message first") };
    assert_eq!(ended_at.unwrap() - started_at.unwrap(), 2_000);
}

/// A message typed while a reply ran keeps its pills, and a chapter its time,
/// when the chat is opened again.
#[test]
fn a_reopened_chat_keeps_an_injected_messages_pills_and_a_chapters_time() {
    let saved: Vec<Message> = serde_json::from_value(json!([
        {"id": "u", "role": "user", "content": "go", "timestamp": "2026-12-23T00:00:00Z"},
        {"id": "a", "role": "assistant", "content": "", "timestamp": "2026-12-23T00:00:05Z",
         "tool_calls": [{"id": "c1", "name": "chapter", "arguments": "{\"title\":\"Read\"}", "result": "ok"}],
         "timeline": [{"kind": "tool", "id": "c1"}]},
        {"id": "i", "role": "assistant", "content": "", "timestamp": "2026-12-23T00:00:06Z",
         "timeline": [{"kind": "user_injection", "text": "and @element:1", "chips": [
             {"kind": "element", "title": "<button> Save", "value": "#save", "path": "1"},
             {"kind": "skill", "title": "tdd"}]}]}
    ]))
    .expect("saved messages");
    let shown = items(&saved);
    let said = shown
        .iter()
        .find(|item| matches!(item, Item::User { text, .. } if text.starts_with("and")))
        .expect("the typed message");
    let mine = pills(&saved);
    let mine = &mine[item_id(said)];
    assert_eq!(mine.len(), 2);
    let element = mine.iter().find(|pill| pill.kind == "element").expect("the element");
    assert_eq!(element.marker.as_deref(), Some("@element:1"));
    assert_eq!(element.hint.as_deref(), Some("selector: #save"));
    let timed = shown.iter().any(|item| {
        matches!(item, Item::Tool { call, .. } if call.tool == "chapter" && call.started_ms.is_some())
    });
    assert!(timed, "{shown:?}");
}

/// A sub-agent's report keeps its whole text; the summary stands in only when
/// nothing longer was saved.
#[test]
fn a_saved_report_shows_the_whole_of_it() {
    for (entry, shown) in [
        (json!({"kind": "agent_report", "name": "scout", "summary": "short", "detail": "the whole report"}), "the whole report"),
        (json!({"kind": "agent_report", "name": "scout", "summary": "short", "detail": ""}), "short"),
    ] {
        let message: Message = serde_json::from_value(json!({
            "id": "m", "role": "assistant", "content": "", "timestamp": "2026-12-23T00:00:01Z",
            "timeline": [entry]
        }))
        .expect("a saved message");
        let items = items(&[message]);
        let body = items.iter().find_map(|item| match item {
            Item::Event { text, .. } => Some(text.to_string()),
            _ => None,
        });
        assert_eq!(body.as_deref(), Some(shown), "{items:?}");
    }
}
