//! Reading a task's transcript, and keeping each tool result in it readable.
//!
//! ## Why tool results are compacted before they are capped
//!
//! The transcript caps every payload at [`MAX_EVENT_TEXT`]. A tool result is
//! a JSON object, and the cap used to cut it as text: an edit's result carries
//! the whole file before and after (`oldContent` / `newContent`, up to 128 KiB
//! a side), so the cut landed in the middle of the old file and every field
//! after it was lost, the line counts included. A long build lost its exit
//! code the same way, behind its output. [`compact_tool_content`] makes the
//! object small first, keeping the fields a reader acts on, so the cap rarely
//! has anything left to cut.

use std::fs;

use serde_json::{Map, Value};

use super::super::inbox::Inbox;
use super::super::task::{cap_text, TaskEvent, MAX_EVENT_TEXT};

/// How much of a command's output a compacted result keeps, from the END:
/// the end is where a build says whether it passed.
const OUTPUT_TAIL_CHARS: usize = 4_000;

/// Every line of a task's transcript that parses, in order.
///
/// A line that does not parse is skipped rather than failing the read: a
/// transcript written by a newer Aurora may have event types this build does
/// not know, and the lines it does know are still the record.
pub fn read_all(inbox: &Inbox, task_id: &str) -> Vec<TaskEvent> {
    let Ok(body) = fs::read_to_string(inbox.transcript_path(task_id)) else {
        return Vec::new();
    };
    body.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<TaskEvent>(line).ok())
        .collect()
}

/// The last `chars` characters of `text`, starting at a line boundary.
fn tail(text: &str, chars: usize) -> (String, bool) {
    let count = text.chars().count();
    if count <= chars {
        return (text.to_string(), false);
    }
    let kept: String = text.chars().skip(count - chars).collect();
    let kept = match kept.find('\n') {
        Some(newline) => kept[newline + 1..].to_string(),
        None => kept,
    };
    (kept, true)
}

/// Drop the before/after copies of a file, leaving their sizes.
///
/// The sizes are kept because an empty "before" is how a reader tells a new
/// file from a changed one.
fn drop_contents(object: &mut Map<String, Value>) {
    for (key, size_key) in [("oldContent", "oldContentChars"), ("newContent", "newContentChars")] {
        if let Some(Value::String(content)) = object.remove(key) {
            object.insert(size_key.to_string(), Value::from(content.chars().count()));
        }
    }
}

/// Make a tool result small enough for the transcript without losing the
/// fields a reader acts on. Not JSON, or already small, passes through.
pub fn compact_tool_content(content: &str) -> String {
    if content.len() <= MAX_EVENT_TEXT / 4 {
        return content.to_string();
    }
    let Ok(mut value) = serde_json::from_str::<Value>(content) else {
        return content.to_string();
    };
    let Some(object) = value.as_object_mut() else {
        return content.to_string();
    };

    drop_contents(object);
    if let Some(Value::Array(files)) = object.get_mut("files") {
        for file in files.iter_mut() {
            if let Some(file) = file.as_object_mut() {
                drop_contents(file);
            }
        }
    }

    // Command output: keep the end, say how much was before it.
    for key in ["stdout", "stderr", "output"] {
        if let Some(Value::String(text)) = object.get(key) {
            let (kept, cut) = tail(text, OUTPUT_TAIL_CHARS);
            if cut {
                let total = text.chars().count();
                object.insert(key.to_string(), Value::String(kept));
                object.insert(format!("{key}TotalChars"), Value::from(total));
            }
        }
    }

    value.to_string()
}

/// [`compact_tool_content`], then the transcript's cap.
pub fn tool_content_for_transcript(content: &str) -> (String, Option<usize>) {
    let compact = compact_tool_content(content);
    let compacted = compact.len() != content.len();
    let (capped, cut) = cap_text(&compact);
    // The length the tool actually produced, whenever any of it is missing.
    (capped, (compacted || cut.is_some()).then_some(content.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_edit_keeps_its_counts_and_loses_the_file_copies() {
        let big = "line\n".repeat(20_000);
        let result = json!({
            "success": true,
            "filesEdited": 1,
            "linesAdded": 3,
            "linesRemoved": 1,
            "files": [{ "path": "src/a.rs", "linesAdded": 3, "linesRemoved": 1,
                        "oldContent": big, "newContent": big }],
        })
        .to_string();
        let (kept, truncated_from) = tool_content_for_transcript(&result);
        let parsed: Value = serde_json::from_str(&kept).expect("still whole JSON");
        assert_eq!(parsed["linesAdded"], 3);
        assert_eq!(parsed["files"][0]["path"], "src/a.rs");
        assert!(parsed["files"][0].get("oldContent").is_none());
        assert_eq!(parsed["files"][0]["oldContentChars"], 100_000);
        assert_eq!(truncated_from, Some(result.len()));
    }

    #[test]
    fn a_long_build_keeps_its_ending_and_exit_code() {
        let mut stdout = "compiling\n".repeat(5_000);
        stdout.push_str("test result: ok. 56 passed; 0 failed\n");
        let result = json!({ "success": true, "stdout": stdout, "stderr": "", "exitCode": 0 })
            .to_string();
        let (kept, _) = tool_content_for_transcript(&result);
        let parsed: Value = serde_json::from_str(&kept).expect("whole JSON");
        assert_eq!(parsed["exitCode"], 0);
        assert!(parsed["stdout"].as_str().unwrap().ends_with("56 passed; 0 failed\n"));
        assert!(parsed["stdoutTotalChars"].as_u64().unwrap() > 50_000);
    }

    #[test]
    fn small_or_plain_text_results_pass_through() {
        assert_eq!(compact_tool_content("{\"ok\":true}"), "{\"ok\":true}");
        let plain = "x".repeat(MAX_EVENT_TEXT);
        assert_eq!(compact_tool_content(&plain), plain);
    }

    #[test]
    fn a_new_file_is_recognisable_after_compaction() {
        let result = json!({
            "success": true, "path": "new.md", "linesAdded": 900, "linesRemoved": 0,
            "oldContent": "", "newContent": "x\n".repeat(9_000),
        })
        .to_string();
        let parsed: Value = serde_json::from_str(&compact_tool_content(&result)).unwrap();
        assert_eq!(parsed["oldContentChars"], 0);
    }
}
