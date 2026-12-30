//! Any other tool, MCP ones included: its result as text, or what it was given
//! while there is no result yet.

use gpui_kit::*;
use serde_json::Value;

use super::{answers, head_of, json, string, Draw, Shown};
use crate::work_log::model::Call;

/// JSON is indented so it can be read.
fn readable(text: &str) -> String {
    serde_json::from_str::<Value>(text.trim())
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| text.to_string())
}

/// What one of Aurora's own tools says in a sentence, when its answer holds
/// nothing else worth reading; or why it failed and what to do.
fn sentence(call: &Call) -> Option<String> {
    let answer = json(call.result.as_deref()).filter(|_| !call.tool.starts_with("mcp_"))?;
    if answer.get("success") == Some(&Value::Bool(false)) {
        let words: Vec<&str> = ["error", "hint"].iter().filter_map(|key| string(&answer, key)).collect();
        return (!words.is_empty()).then(|| words.join("\n\n"));
    }
    let holds_more = answer.as_object()?.values().any(|v| v.is_array() || v.is_object());
    string(&answer, "message").filter(|_| !holds_more).map(str::to_string)
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Shown {
    let text = call
        .result
        .as_deref()
        .filter(|text| !text.is_empty() && Some(*text) != call.error.as_deref())
        .map(|text| answers::text(call).or_else(|| sentence(call)).unwrap_or_else(|| readable(text)))
        .or_else(|| (!call.output.is_empty()).then(|| call.output.to_string()))
        .or_else(|| call.result.is_none().then(|| readable(&call.args)))
        .unwrap_or_default();
    let (shown, left) = head_of(&text);
    let mut block = draw.block();
    if !shown.is_empty() {
        block = block.child(draw.text("text", shown.to_string()));
    }
    if left > 0 {
        block = block.child(draw.note(format!("{left} more lines")));
    }
    Shown {
        head: None,
        body: block.into_any_element(),
    }
}
