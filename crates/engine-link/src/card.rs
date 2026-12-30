//! A tool call as its item, built the same way for a live turn and a saved
//! one, so both give the same card.

use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus};
use serde_json::Value;

use crate::tool_text;

/// `call_tool` is an envelope round another tool: the call is that tool's.
/// The saved chat already holds it unwrapped; doing it twice changes nothing.
pub fn unwrap<'a>(name: &'a str, input: &'a Value) -> (&'a str, &'a Value) {
    match (name, input["name"].as_str()) {
        ("call_tool", Some(inner)) => (inner, &input["arguments"]),
        _ => (name, input),
    }
}

/// How a call went: still running, or with what came back.
pub enum Outcome<'a> {
    Running,
    /// Ended with no result: stopped, or the chat never got one.
    Lost,
    Done { content: &'a str, is_error: bool },
}

/// The item of a call whose arguments are complete.
pub fn item(id: &str, name: &str, input: &Value, outcome: Outcome) -> Item {
    let (tool, input) = unwrap(name, input);
    let (label, summary) = tool_text::label(tool, input);
    let mut call = ToolCall {
        tool: tool.to_string(),
        args: serde_json::to_string(input).unwrap_or_default().into(),
        args_complete: true,
        ..ToolCall::default()
    };
    let status = match outcome {
        Outcome::Running => ToolStatus::Running,
        // A chapter is a heading: it needs no result.
        Outcome::Lost if tool == "chapter" => ToolStatus::Done,
        Outcome::Lost => ToolStatus::Failed,
        Outcome::Done { content, is_error } => {
            let shared: Arc<str> = content.into();
            if is_error {
                call.error = Some(shared);
            } else {
                call.result = Some(shared);
            }
            (call.lines_added, call.lines_removed) = lines(content);
            if tool_text::failed(content, is_error) {
                ToolStatus::Failed
            } else {
                ToolStatus::Done
            }
        }
    };
    Item::Tool { id: id.to_string(), name: label, summary, status, call: Arc::new(call) }
}

/// The lines a file change added and removed, when its result says.
fn lines(content: &str) -> (Option<u32>, Option<u32>) {
    let Ok(value) = serde_json::from_str::<Value>(content) else { return (None, None) };
    let count = |key: &str| value[key].as_u64().and_then(|n| u32::try_from(n).ok());
    (count("linesAdded"), count("linesRemoved"))
}
