//! The changes of turns that are still running. The engine saves the whole of a
//! changed file only when its turn ends; until then the saved chat names the
//! edit without its lines, and Review said "No file changes yet" beside a card
//! that showed them (Alvan, 2026-12-28). The window hears every edit in full, so
//! it keeps them here until the saved chat has them.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, BorrowAppContext as _, Global};
use serde_json::{json, Value};

use super::model::TOOLS;

#[derive(Clone)]
struct Edit {
    id: String,
    tool: String,
    args: Arc<str>,
    result: Arc<str>,
}

#[derive(Default)]
pub(super) struct Live(HashMap<String, Vec<Edit>>);

impl Global for Live {}

/// A call ended in `chat`. Only file changes are kept, each once.
pub fn note_edit(chat: &str, id: &str, tool: &str, args: &Arc<str>, result: &Arc<str>, cx: &mut App) {
    if !TOOLS.contains(&tool) {
        return;
    }
    if cx.try_global::<Live>().is_none() {
        cx.set_global(Live::default());
    }
    let known = cx.global::<Live>().0.get(chat).is_some_and(|edits| edits.iter().any(|edit| edit.id == id));
    if known {
        return;
    }
    let edit = Edit { id: id.into(), tool: tool.into(), args: args.clone(), result: result.clone() };
    cx.update_global::<Live, _>(|live, _| live.0.entry(chat.into()).or_default().push(edit));
}

/// The turn is over: the saved chat holds its changes now.
pub fn settled(chat: &str, cx: &mut App) {
    if cx.try_global::<Live>().is_some_and(|live| live.0.contains_key(chat)) {
        cx.update_global::<Live, _>(|live, _| live.0.remove(chat));
    }
}

/// The saved chat with the running turn's edits in full, in its own shape.
pub(super) fn with_live(mut thread: Value, edits: Vec<Value>) -> Value {
    if edits.is_empty() {
        return thread;
    }
    // One the saved chat already holds in full is not counted twice.
    let saved: Vec<String> = thread["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|message| message["tool_calls"].as_array().into_iter().flatten())
        .filter(|call| call["result"].as_str().is_some_and(|result| result.contains("\"newContent\"")))
        .filter_map(|call| call["id"].as_str().map(str::to_string))
        .collect();
    let edits: Vec<Value> = edits
        .into_iter()
        .filter(|edit| !saved.iter().any(|id| edit["id"] == id.as_str()))
        .collect();
    if edits.is_empty() {
        return thread;
    }
    // Said by the same turn: its last message on disk is the assistant's too.
    let message = json!({ "role": "assistant", "tool_calls": edits });
    match thread["messages"].as_array_mut() {
        Some(messages) => messages.push(message),
        None => thread = json!({ "messages": [message] }),
    }
    thread
}

/// The running turn's edits in the saved chat's shape.
pub(super) fn edits(chat: &str, cx: &App) -> Vec<Value> {
    let Some(edits) = cx.try_global::<Live>().and_then(|live| live.0.get(chat)) else {
        return Vec::new();
    };
    edits
        .iter()
        .map(|edit| json!({ "id": edit.id, "name": edit.tool, "arguments": &*edit.args, "result": &*edit.result }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::model::{collect, Scope};
    use super::with_live;
    use serde_json::{json, Value};

    fn call(id: &str, result: Value) -> Value {
        json!({ "id": id, "name": "file_edit", "arguments": "{}", "result": result.to_string() })
    }

    #[test]
    fn a_running_turns_edits_stand_with_the_saved_ones_and_none_twice() {
        let whole = |old: &str, new: &str| json!({ "path": "a.rs", "oldContent": old, "newContent": new });
        // As the engine writes it: the last turn in full, the running one without.
        let thread = json!({ "messages": [
            { "role": "user", "content": "one" },
            { "role": "assistant", "tool_calls": [call("1", whole("1\n", "2\n"))] },
            { "role": "user", "content": "two" },
            { "role": "assistant", "tool_calls": [call("2", json!({ "path": "a.rs", "linesAdded": 1 }))] },
        ]});
        assert_eq!(collect(&thread, Scope::Last).len(), 0, "the fault: nothing of the running turn");
        let live = vec![call("1", whole("1\n", "2\n")), call("2", whole("2\n", "3\n"))];
        let thread = with_live(thread, live);
        let all = collect(&thread, Scope::All);
        assert_eq!((all.len(), all[0].edits, &*all[0].source.0, &*all[0].source.1), (1, 2, "1\n", "3\n"));
        let last = collect(&thread, Scope::Last);
        assert_eq!((last.len(), last[0].edits), (1, 1));
        // A chat with nothing saved yet.
        assert_eq!(collect(&with_live(Value::Null, vec![call("1", whole("", "x\n"))]), Scope::All).len(), 1);
    }
}
