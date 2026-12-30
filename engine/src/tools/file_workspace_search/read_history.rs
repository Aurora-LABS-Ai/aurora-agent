//! The files a conversation has seen, read back from its saved transcript.
//!
//! [`super::read_tracker`] lives in the memory of one running Aurora. Without
//! this, every restart (and every other Aurora on the PC that continues the
//! chat, such as `aurora --cli`) started a long chat with an empty list, and
//! `read_gate` then told the agent a file it had read in full "has not been
//! read in this chat". Measured 2026-12-11: `RecorderApi.h` read whole at
//! 14:14, Aurora restarted nine times, the edit at 05:35 refused. The agent
//! blamed compaction and re-read; a less careful one stops.
//!
//! The transcript is the record of what the agent was actually shown, so the
//! list is rebuilt from it once per conversation per run, before the first
//! refusal could be given. It records exactly what the live tools record:
//!
//! - `file_read`: the files it returned (all of them when the result is not
//!   one the tool marked as failed for that file);
//! - `file_write`, `file_edit`, `search_replace`: the files changed;
//! - `grep`: files whose LINES came back (`matches[].file`), not file lists;
//! - `code`: files a search passage came from (`results[].path`).
//!
//! Paths come back as the transcript spells them; the caller resolves each
//! with the same resolver the tools use, so the keys agree.

use std::collections::HashMap;

use serde_json::Value;

/// Paths the saved conversation shows the agent read or wrote, in the
/// spelling the transcript holds (relative or absolute). Unparsable lines are
/// skipped: one torn line must not cost the whole list.
pub(crate) fn seen_paths(jsonl: &str) -> Vec<String> {
    let mut calls: HashMap<String, (String, Value)> = HashMap::new();
    let mut out = Vec::new();
    for line in jsonl.lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(blocks) = message.get("blocks").and_then(Value::as_array) else {
            continue;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    if let (Some(id), Some(name)) = (
                        block.get("id").and_then(Value::as_str),
                        block.get("name").and_then(Value::as_str),
                    ) {
                        let input = block.get("input").cloned().unwrap_or(Value::Null);
                        calls.insert(id.to_string(), (name.to_string(), input));
                    }
                }
                Some("tool_result") => {
                    if block.get("is_error").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    let Some((name, input)) = block
                        .get("tool_use_id")
                        .and_then(Value::as_str)
                        .and_then(|id| calls.get(id))
                    else {
                        continue;
                    };
                    let content = result_text(block.get("content"));
                    collect(name, input, &content, &mut out);
                }
                _ => {}
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A result's text, whether saved as one string or as text blocks.
fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn str_paths(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(path)) => vec![path.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// `path` of every entry in `items` that is not marked `success: false`.
fn succeeded(items: &[Value], key: &str) -> Vec<String> {
    items
        .iter()
        .filter(|item| item.get("success").and_then(Value::as_bool) != Some(false))
        .filter_map(|item| item.get(key).and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

fn collect(name: &str, input: &Value, content: &str, out: &mut Vec<String>) {
    let result = serde_json::from_str::<Value>(content).ok();
    let failed = result
        .as_ref()
        .and_then(|r| r.get("success"))
        .and_then(Value::as_bool)
        == Some(false);
    let files = result
        .as_ref()
        .and_then(|r| r.get("files"))
        .and_then(Value::as_array);
    match name {
        // A read result too large to keep inline is saved beside the chat and
        // replaced by a pointer, so it does not parse: the call's own paths
        // stand in for it then.
        "file_read" => {
            if failed {
                return;
            }
            match files {
                Some(files) => out.extend(succeeded(files, "path")),
                None => out.extend(str_paths(input.get("path"))),
            }
        }
        "file_write" | "file_edit" | "search_replace" => {
            let Some(result) = result.as_ref() else {
                return;
            };
            if failed {
                return;
            }
            match files {
                // Several files in one call: only those it changed.
                Some(files) => out.extend(succeeded(files, "path")),
                None => {
                    if let Some(path) = result.get("path").and_then(Value::as_str) {
                        out.push(path.to_string());
                    }
                }
            }
        }
        "grep" => {
            if let Some(matches) = result.as_ref().and_then(|r| r.get("matches")).and_then(Value::as_array) {
                out.extend(
                    matches
                        .iter()
                        .filter_map(|m| m.get("file").and_then(Value::as_str))
                        .map(str::to_string),
                );
            }
        }
        "code" => {
            if let Some(results) = result.as_ref().and_then(|r| r.get("results")).and_then(Value::as_array) {
                out.extend(
                    results
                        .iter()
                        .filter_map(|r| r.get("path").and_then(Value::as_str))
                        .map(str::to_string),
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, name: &str, input: Value) -> String {
        serde_json::json!({"role": "assistant", "blocks": [{"type": "tool_use", "id": id, "name": name, "input": input}]})
            .to_string()
    }

    fn result(id: &str, content: Value, is_error: bool) -> String {
        serde_json::json!({"role": "tool", "blocks": [{"type": "tool_result", "tool_use_id": id,
            "content": content.to_string(), "is_error": is_error}]})
            .to_string()
    }

    #[test]
    fn reads_writes_edits_and_search_hits_count_and_refusals_do_not() {
        let lines = [
            // The recorder chat's read: two files in one call.
            call("r1", "file_read", serde_json::json!({"path": ["native/src/security/RecorderApi.h", "native/src/security/README.md"]})),
            result("r1", serde_json::json!({"success": true, "files": [
                {"path": "native/src/security/RecorderApi.h", "success": true},
                {"path": "native/src/security/README.md", "success": true}]}), false),
            // A read that found nothing for one of its files.
            call("r2", "file_read", serde_json::json!({"path": ["a.rs", "gone.rs"]})),
            result("r2", serde_json::json!({"success": true, "files": [
                {"path": "a.rs", "success": true}, {"path": "gone.rs", "success": false}]}), false),
            // A read too large to keep inline: only a pointer was saved.
            call("r3", "file_read", serde_json::json!({"path": "big.log"})),
            "{\"role\":\"tool\",\"blocks\":[{\"type\":\"tool_result\",\"tool_use_id\":\"r3\",\"content\":\"[saved to tool-results/r3.txt]\"}]}".to_string(),
            // The refusal itself must not count as a read.
            call("e1", "file_edit", serde_json::json!({"path": "never.h"})),
            result("e1", serde_json::json!({"success": false, "path": "never.h", "needsRead": true}), false),
            // A partial multi-file edit: only the applied file.
            call("e2", "file_edit", serde_json::json!({"edits": [{"path": "x.cpp"}, {"path": "y.h"}]})),
            result("e2", serde_json::json!({"success": true, "partial": true, "files": [{"path": "x.cpp", "success": true}]}), false),
            call("w1", "file_write", serde_json::json!({"path": "new.md"})),
            result("w1", serde_json::json!({"success": true, "path": "new.md"}), false),
            // Search hits with lines count; a grep file list does not.
            call("g1", "grep", serde_json::json!({"pattern": "x"})),
            result("g1", serde_json::json!({"matches": [{"file": "hit.py", "content": "x"}], "files": null}), false),
            call("g2", "grep", serde_json::json!({"pattern": "y", "output_mode": "files"})),
            result("g2", serde_json::json!({"matches": null, "files": ["listed.py"]}), false),
            call("c1", "code", serde_json::json!({"op": "search"})),
            result("c1", serde_json::json!({"results": [{"path": "src/found.ts"}]}), false),
            // An errored call shows nothing.
            call("r4", "file_read", serde_json::json!({"path": "denied.txt"})),
            result("r4", serde_json::json!("access denied"), true),
        ];
        let got = seen_paths(&lines.join("\n"));
        assert_eq!(
            got,
            [
                "a.rs", "big.log", "hit.py", "native/src/security/README.md",
                "native/src/security/RecorderApi.h", "new.md", "src/found.ts", "x.cpp",
            ]
        );
    }

    #[test]
    fn a_torn_line_costs_only_itself() {
        let lines = [
            "{\"role\":\"assist".to_string(),
            call("r1", "file_read", serde_json::json!({"path": "kept.rs"})),
            result("r1", serde_json::json!({"success": true, "path": "kept.rs"}), false),
        ];
        assert_eq!(seen_paths(&lines.join("\n")), ["kept.rs"]);
    }
}
