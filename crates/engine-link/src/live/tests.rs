use super::*;
use serde_json::json;

fn started() -> Live {
    let mut live = Live::default();
    live.begin("t", "c", "hello", Vec::new(), 0, 10);
    live
}

fn step(live: &mut Live, event: Value) -> Vec<ChatEvent> {
    live.handle("agent_event", &json!({"turn_id": "t", "seq": 1, "event": event}), 20)
}

/// The tool item of the last event.
fn card_of(events: &[ChatEvent]) -> (&str, &str, &ToolStatus, &aurora_chat_model::ToolCall) {
    match events.last() {
        Some(ChatEvent::ItemUpsert { item: Item::Tool { name, summary, status, call, .. }, .. }) => {
            (name, summary, status, call)
        }
        other => panic!("expected a tool item, got {other:?}"),
    }
}

#[test]
fn a_call_appears_with_its_first_byte_and_grows() {
    let mut live = started();
    let first = step(&mut live, json!({"type": "tool_use_delta", "id": "k", "name": "file_write", "arguments": "{\"path\""}));
    let (_, _, status, call) = card_of(&first);
    assert_eq!((status, call.args_complete, &*call.args), (&ToolStatus::Running, false, "{\"path\""));
    let more = step(&mut live, json!({"type": "tool_use_delta", "id": "k", "name": "file_write", "arguments": "{\"path\":\"a\"}"}));
    assert_eq!(more, vec![ChatEvent::ArgsDelta { chat_id: "c".into(), item_id: "k".into(), text: ":\"a\"}".into() }]);
    let whole = step(&mut live, json!({"type": "tool_use", "id": "k", "name": "file_write", "input": {"path": "a"}}));
    let (name, summary, _, call) = card_of(&whole);
    assert_eq!((name, summary, call.args_complete, call.started_ms), ("Write", "a", true, Some(20)));
}

#[test]
fn a_commands_output_is_added_to_its_call_and_kept_at_the_end() {
    let mut live = started();
    step(&mut live, json!({"type": "tool_use", "id": "k", "name": "shell_execute", "input": {"command": "pnpm test"}}));
    let out = live.handle("shell-stream-k", &json!({"stream": "stdout", "data": "ok\n", "done": false}), 30);
    assert_eq!(out, vec![ChatEvent::OutputDelta { chat_id: "c".into(), item_id: "k".into(), text: "ok\n".into() }]);
    let done = step(&mut live, json!({"type": "tool_execution_result", "id": "k", "content": "{\"exitCode\":1}", "is_error": false}));
    let (_, _, status, call) = card_of(&done);
    assert_eq!(status, &ToolStatus::Failed);
    assert_eq!((&*call.output, call.result.as_deref(), call.error.as_deref()), ("ok\n", Some("{\"exitCode\":1}"), None));
}

/// 50 MB of output: every piece still goes to the window, the link keeps the
/// end only, and the result is whole.
#[test]
fn a_commands_long_output_is_kept_as_its_end() {
    let mut live = started();
    step(&mut live, json!({"type": "tool_use", "id": "k", "name": "shell_execute", "input": {"command": "yes"}}));
    let piece = format!("{}é\n", "x".repeat(32 * 1024 - 3));
    for _ in 0..1600 {
        let payload = json!({ "stream": "stdout", "data": piece, "done": false });
        let out = live.handle("shell-stream-k", &payload, 30);
        assert!(matches!(out.as_slice(), [ChatEvent::OutputDelta { text, .. }] if *text == piece));
    }
    let result = "r".repeat(1024 * 1024);
    let done = step(&mut live, json!({"type": "tool_execution_result", "id": "k", "content": result, "is_error": false}));
    let (_, _, _, call) = card_of(&done);
    assert!(call.output.len() <= aurora_chat_model::LIVE_OUTPUT_MAX && call.output.ends_with("é\n"));
    assert_eq!(call.result.as_deref().map(str::len), Some(result.len()));
}

#[test]
fn checklist_calls_have_no_row() {
    let mut live = started();
    let call = json!({"type": "tool_use", "id": "k", "name": "TaskCreate", "input": {"content": "x"}});
    assert!(step(&mut live, call).is_empty());
}

#[test]
fn a_turn_ends_once_with_its_end_time_and_a_stop_is_not_a_failure() {
    let mut live = started();
    step(&mut live, json!({"type": "tool_use", "id": "k", "name": "grep", "input": {"pattern": "x"}}));
    let ended = live.handle("agent_turn_error", &json!({"turnId": "t", "error": "401 bad key"}), 40);
    assert_eq!(card_of(&ended[..1]).2, &ToolStatus::Failed);
    assert!(matches!(&ended[1], ChatEvent::ItemUpsert { item: Item::User { ended_at: Some(40), .. }, .. }));
    assert!(matches!(&ended[2], ChatEvent::TurnFailed { error, .. } if error == "401 bad key"));
    assert!(live.handle("agent_turn_error", &json!({"turnId": "t", "error": "401"}), 50).is_empty());

    let mut live = started();
    let stopped = live.handle("agent_turn_error", &json!({"turnId": "t", "error": "cancelled"}), 40);
    assert!(matches!(stopped.last(), Some(ChatEvent::TurnFinished { .. })));
}

#[test]
fn a_refused_call_says_so() {
    let mut live = started();
    step(&mut live, json!({"type": "tool_use", "id": "k", "name": "delete_path", "input": {"path": "a"}}));
    let asked = live.handle("agent_permission_request", &json!({"turnId": "t", "toolUseId": "k", "toolName": "delete_path"}), 30);
    let (_, summary, status, _) = card_of(&asked);
    assert_eq!((summary, status), (NO_APPROVAL, &ToolStatus::Failed));
}

#[test]
fn a_message_typed_during_a_reply_brings_its_pills() {
    let mut live = started();
    step(&mut live, json!({"type": "queued_message_injected", "text": "and tests", "origin": "user",
        "chips": [{"kind": "skill", "title": "tdd"}]}));
    let pills = live.take_pills();
    assert_eq!(pills.len(), 1);
    let (chat, item, pills) = &pills[0];
    assert_eq!((chat.as_str(), item.as_str(), pills[0].title.as_str()), ("c", "t0-1", "tdd"));
    assert!(live.take_pills().is_empty(), "handed over once");
}

/// As `saved.rs` reads the same turn back.
#[test]
fn a_turn_a_sub_agents_report_started_opens_with_its_card() {
    let mut live = Live::default();
    let events = live.begin_report("t", "c", "What it found.", Some("Mira".into()), 1, 10);
    let card = events.iter().find_map(|event| match event {
        ChatEvent::ItemUpsert { item: Item::Event { id, kind, title, text }, .. } => {
            Some((id.as_str(), kind, title.as_str(), &**text))
        }
        _ => None,
    });
    assert_eq!(card, Some(("t1-1", &EventKind::AgentReport, "Mira", "What it found.")));
}

#[test]
fn another_turns_events_are_ignored() {
    let mut live = started();
    assert!(live.handle("agent_event", &json!({"turn_id": "sub", "event": {"type": "text_delta", "delta": "x"}}), 1).is_empty());
}
