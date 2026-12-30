//! Agent runtime — a tool result as the model reads it.
//!
//! Tools answer with a JSON envelope, and the transcript keeps that envelope:
//! the window draws its file views, shell cards and search lists from it, live
//! and on reload. The model was handed the same string, which meant a file
//! arrived as ONE JSON string (`"  1\tconst a = \"x\";\n  2\t…"`), a command's
//! output arrived the same way behind an echo of the command it had just sent,
//! and a search arrived as an array of objects. Measured over the chats of
//! 2026-10-25 to 2026-11-12: 178,000 escaped quotes and backslashes in the
//! files Opus and GPT-6.1 Sol read, and the wrapper was 48% (Opus) and 60%
//! (Sol) of every shell result.
//!
//! Here the envelope is redrawn as text for the request only: file text as the
//! file has it, output as the terminal printed it, matches as `rg` prints
//! them, and the fields that say something as `key: value` lines under the
//! names the prompt and the tool descriptions already use. The transcript is
//! not touched.
//!
//! Same contract as [`fold_message_context`]: an API-view transform that is a
//! pure function of the stored message, so one history always renders to the
//! same bytes and the provider's cached prefix holds. The live request, the
//! cache-sharing compaction request and the open-stream bridge all go through
//! it, or they would describe one result two ways.
//!
//! Anything this module does not recognise is passed through as it is stored:
//! another tool, a failed call, a result that is not a JSON object, a read
//! that carries a picture.

use super::*;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Is `tool`'s result redrawn for the model?
fn is_redrawn(tool: &str) -> bool {
    matches!(
        tool,
        "file_read" | "multi_file_read" | "shell_execute" | "shell_read_output" | "grep"
    )
}

/// The request's copy of `messages`, with every recognised tool result as text.
///
/// The tool behind a result is the one its call names, looked up through the
/// `call_tool` envelope when there is one. A result whose call is not in the
/// slice (a compaction cut, a repaired thread) is left as stored.
pub(super) fn render_tool_results(mut messages: Vec<ConversationMessage>) -> Vec<ConversationMessage> {
    let mut tools: HashMap<String, String> = HashMap::new();
    for message in &messages {
        for block in &message.blocks {
            if let ContentBlock::ToolUse { id, name, input } = block {
                let (identity, _) = crate::tools::tool_search::call_identity(name, input);
                if is_redrawn(identity) {
                    tools.insert(id.clone(), identity.to_string());
                }
            }
        }
    }
    if tools.is_empty() {
        return messages;
    }
    for message in messages.iter_mut() {
        if message.role != MessageRole::Tool {
            continue;
        }
        for block in message.blocks.iter_mut() {
            let ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } = block
            else {
                continue;
            };
            if is_error.unwrap_or(false) {
                continue;
            }
            let Some(tool) = tools.get(tool_use_id.as_str()) else {
                continue;
            };
            if let Some(text) = model_text(tool, content) {
                *content = text;
            }
        }
    }
    messages
}

/// One stored result as text, or `None` to send it as it is stored.
pub(super) fn model_text(tool: &str, content: &str) -> Option<String> {
    if !is_redrawn(tool) {
        return None;
    }
    let (lead, json) = split_lead(content)?;
    let Value::Object(map) = serde_json::from_str::<Value>(json).ok()? else {
        return None;
    };
    // A result the clamp moved whole to a file (`tool_spill::spill_whole_json`)
    // has the same shape whatever tool made it.
    let body = if map.contains_key("fullResult") && map.get("preview").is_some_and(Value::is_string)
    {
        moved_text(&map)
    } else {
        match tool {
            "file_read" | "multi_file_read" => read_text(&map)?,
            "shell_execute" => shell_text(&map),
            "shell_read_output" => output_text(&map),
            "grep" => grep_text(&map),
            _ => return None,
        }
    };
    Some(format!("{lead}{}", body.trim_end()))
}

/// Split off what stands in front of the JSON. A read that mixed pictures with
/// text files is "markers and captions, a blank line, then the batch JSON"
/// (see `number_read_content`); the pictures stay exactly where they are.
fn split_lead(content: &str) -> Option<(&str, &str)> {
    if content.trim_start().starts_with('{') {
        return Some(("", content));
    }
    let close = crate::api::aurora_image::CLOSE;
    let after = content.rfind(close)? + close.len();
    let start = after + content[after..].find("\n{")? + 1;
    Some((&content[..start], &content[start..]))
}

/// Which fields of an envelope get no line of their own.
struct Lines<'a> {
    /// Drawn elsewhere (the text itself), or said by another field.
    skip: &'a [&'a str],
    /// Booleans whose `false` is the news. Every other `false` is left out.
    keep_false: &'a [&'a str],
    /// Counts that only matter when they are not zero.
    skip_zero: &'a [&'a str],
}

/// One `key: value` line per field that says something, in the order the tool
/// wrote them. `null`, an empty string, an empty list, `success: true` and a
/// plain `false` say nothing.
fn push_lines(out: &mut String, map: &Map<String, Value>, rules: &Lines<'_>) {
    for (key, value) in map {
        let name = key.as_str();
        if rules.skip.contains(&name) {
            continue;
        }
        let text = match value {
            Value::Null => continue,
            Value::Bool(true) if name == "success" => continue,
            Value::Bool(false) if !rules.keep_false.contains(&name) => continue,
            Value::Bool(flag) => flag.to_string(),
            Value::Number(number) => {
                if rules.skip_zero.contains(&name) && number.as_f64() == Some(0.0) {
                    continue;
                }
                number.to_string()
            }
            Value::String(text) if text.is_empty() => continue,
            Value::String(text) => text.clone(),
            Value::Array(items) if items.is_empty() => continue,
            Value::Object(fields) => line_range(fields).unwrap_or_else(|| value.to_string()),
            Value::Array(_) => value.to_string(),
        };
        out.push_str(name);
        out.push_str(": ");
        out.push_str(&text);
        out.push('\n');
    }
}

/// `{"startLine":1,"endLine":450}` as `lines 1-450`.
fn line_range(fields: &Map<String, Value>) -> Option<String> {
    if fields.len() != 2 {
        return None;
    }
    let start = fields.get("startLine")?.as_u64()?;
    let end = fields.get("endLine")?.as_u64()?;
    Some(format!("lines {start}-{end}"))
}

/// `text` under a `--- label ---` line, ending in exactly one line break.
fn push_section(out: &mut String, label: &str, text: &str) {
    out.push_str("--- ");
    out.push_str(label);
    out.push_str(" ---\n");
    out.push_str(text.trim_end_matches(['\r', '\n']));
    out.push('\n');
}

fn text_field<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or("")
}

// ── file_read ───────────────────────────────────────────────────────────

/// What a read says about one file besides its text. `fullPath`, `size` and
/// `largeFile` repeat the path and the warning; `longLinesCut` is the list
/// `longLineNote` already puts in words.
const FILE_LINES: Lines<'static> = Lines {
    skip: &[
        "path",
        "content",
        "files",
        "lineNumbers",
        "exactRead",
        "fullPath",
        "size",
        "largeFile",
        "longLinesCut",
        "filesRead",
        "filesError",
        "totalFiles",
        "totalContentSize",
        "totalTime",
        "averageTimePerFile",
    ],
    keep_false: &["success", "exists"],
    skip_zero: &["omittedLinesBefore", "omittedLinesAfter"],
};

/// A read: the note about line numbers once, then each file under
/// `=== path ===` with what the read says about it and its numbered text.
///
/// `None` for a read that carries a picture inside the JSON: the provider
/// adapters find a picture by its marker, and that stays in the form they
/// already handle.
fn read_text(map: &Map<String, Value>) -> Option<String> {
    let mut out = String::new();
    if let Some(note) = map.get("lineNumbers").and_then(Value::as_str) {
        out.push_str(note);
        out.push_str("\n\n");
    }
    match map.get("files").and_then(Value::as_array) {
        Some(files) => {
            let failed = map.get("filesError").and_then(Value::as_u64).unwrap_or(0);
            if failed > 0 {
                out.push_str(&format!(
                    "filesError: {failed} of {} files could not be read\n",
                    files.len()
                ));
            }
            push_lines(&mut out, map, &FILE_LINES);
            for file in files {
                let entry = file.as_object()?;
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push('\n');
                }
                push_file(&mut out, entry)?;
            }
        }
        None => push_file(&mut out, map)?,
    }
    Some(out)
}

fn push_file(out: &mut String, entry: &Map<String, Value>) -> Option<()> {
    let content = text_field(entry, "content");
    if crate::api::aurora_image::has_marker(content) {
        return None;
    }
    if let Some(path) = entry.get("path").and_then(Value::as_str) {
        out.push_str("=== ");
        out.push_str(path);
        out.push_str(" ===\n");
    }
    push_lines(out, entry, &FILE_LINES);
    if entry.get("longLineNote").is_none() {
        if let Some(cut) = entry.get("longLinesCut").filter(|cut| !cut.is_null()) {
            out.push_str(&format!("longLinesCut: {cut}\n"));
        }
    }
    if !content.is_empty() {
        out.push_str(content);
        if !content.ends_with('\n') {
            out.push('\n');
        }
    }
    Some(())
}

// ── shell_execute ───────────────────────────────────────────────────────

/// A command's result: how it ended, then what it printed.
///
/// The command, its shell, its folder and the `intent` Aurora classified it
/// under are not repeated: the model sent the first three in the call this
/// result answers, and `shellNote` speaks up when Aurora ran it differently.
/// `timeoutMs` is only worth a line when the timeout is what ended the run.
fn shell_text(map: &Map<String, Value>) -> String {
    let timed_out = map.get("timedOut").and_then(Value::as_bool).unwrap_or(false);
    let mut skip = vec!["command", "intent", "type", "shell", "cwd", "stdout", "stderr"];
    if !timed_out {
        skip.push("timeoutMs");
    }
    let mut out = String::new();
    push_lines(
        &mut out,
        map,
        &Lines {
            skip: &skip,
            keep_false: &["success"],
            skip_zero: &[],
        },
    );
    let stdout = unix_breaks(text_field(map, "stdout"));
    let stderr = unix_breaks(text_field(map, "stderr"));
    if !stdout.trim().is_empty() {
        push_section(&mut out, "stdout", &stdout);
    }
    if !stderr.trim().is_empty() {
        push_section(&mut out, "stderr", &stderr);
    }
    let started_elsewhere = map.contains_key("processId") || map.contains_key("outputFile");
    if stdout.trim().is_empty() && stderr.trim().is_empty() && !started_elsewhere {
        out.push_str("(no output)\n");
    }
    out
}

/// A console's `\r\n` as `\n`. What a program printed is read, never matched
/// byte for byte, and the carriage returns only cost tokens. File text is
/// never passed through this: an edit has to reproduce it exactly.
fn unix_breaks(text: &str) -> String {
    text.replace("\r\n", "\n")
}

// ── shell_read_output ───────────────────────────────────────────────────

/// A slice of a background run's log. `running: false` is kept: it is how the
/// model learns the run is over.
fn output_text(map: &Map<String, Value>) -> String {
    let mut out = String::new();
    push_lines(
        &mut out,
        map,
        &Lines {
            skip: &["output", "exactRead"],
            keep_false: &["success", "running"],
            skip_zero: &["waitedMs"],
        },
    );
    let output = unix_breaks(text_field(map, "output"));
    if !output.trim().is_empty() {
        push_section(&mut out, "output", &output);
    }
    out
}

// ── grep ────────────────────────────────────────────────────────────────

/// A search the way `rg` prints one: a path, then `line:text` for a match and
/// `line-text` for a line of context, `--` between matches that carry context.
/// The pattern is not repeated; the totals and Aurora's message are.
fn grep_text(map: &Map<String, Value>) -> String {
    let mut out = String::new();
    push_lines(
        &mut out,
        map,
        &Lines {
            skip: &["pattern", "tool", "matches", "files", "counts"],
            keep_false: &["success"],
            skip_zero: &[],
        },
    );
    if let Some(files) = map.get("files").and_then(Value::as_array) {
        for file in files.iter().filter_map(Value::as_str) {
            out.push_str(file);
            out.push('\n');
        }
    }
    if let Some(counts) = map.get("counts").and_then(Value::as_array) {
        for row in counts.iter().filter_map(Value::as_object) {
            let file = text_field(row, "file");
            let count = row.get("count").and_then(Value::as_u64).unwrap_or(0);
            out.push_str(&format!("{file}: {count}\n"));
        }
    }
    let mut current_file: Option<&str> = None;
    let mut previous_had_context = false;
    let matches = map.get("matches").and_then(Value::as_array);
    for found in matches.into_iter().flatten().filter_map(Value::as_object) {
        let file = text_field(found, "file");
        let line = found.get("lineNumber").and_then(Value::as_u64).unwrap_or(0);
        let before = context_lines(found, "beforeContext");
        let after = context_lines(found, "afterContext");
        let has_context = !before.is_empty() || !after.is_empty();
        if current_file != Some(file) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(file);
            out.push('\n');
            current_file = Some(file);
        } else if has_context || previous_had_context {
            out.push_str("--\n");
        }
        previous_had_context = has_context;
        let before_start = found
            .get("beforeContextStartLine")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| line.saturating_sub(before.len() as u64));
        for (offset, text) in before.iter().enumerate() {
            out.push_str(&format!("{}-{}\n", before_start + offset as u64, one_line(text)));
        }
        out.push_str(&format!("{line}:{}\n", one_line(text_field(found, "content"))));
        let after_start = found
            .get("afterContextStartLine")
            .and_then(Value::as_u64)
            .unwrap_or(line + 1);
        for (offset, text) in after.iter().enumerate() {
            out.push_str(&format!("{}-{}\n", after_start + offset as u64, one_line(text)));
        }
    }
    out
}

fn context_lines<'a>(found: &'a Map<String, Value>, key: &str) -> Vec<&'a str> {
    found
        .get(key)
        .and_then(Value::as_array)
        .map(|lines| lines.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn one_line(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

// ── a result moved whole to a file ──────────────────────────────────────

/// The small envelope left behind when a whole result went to a file: its
/// short fields, where the rest is, and the head and tail as text. The preview
/// was a JSON document inside a JSON string; it is printed once, unescaped.
fn moved_text(map: &Map<String, Value>) -> String {
    let mut out = String::new();
    push_lines(
        &mut out,
        map,
        &Lines {
            skip: &["preview", "command", "intent", "type", "pattern", "tool"],
            keep_false: &["success", "running"],
            skip_zero: &[],
        },
    );
    push_section(&mut out, "preview", text_field(map, "preview"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::api_client::{ApiError, TurnUsage};
    use async_trait::async_trait;
    use serde_json::json;
    use std::sync::Mutex;

    fn text(tool: &str, value: Value) -> String {
        model_text(tool, &value.to_string()).expect("redrawn")
    }

    #[test]
    fn a_file_arrives_as_its_own_text_not_as_a_json_string() {
        let stored = json!({
            "success": true, "filesRead": 1, "filesError": 0, "totalFiles": 1,
            "totalContentSize": 40, "contentLimitReached": false, "totalTime": 0,
            "averageTimePerFile": 0,
            "files": [{
                "path": "src/a.ts", "success": true, "lines": 2,
                "content": "  1\tconst a = \"x\\y\";\n  2\treturn a;\n"
            }],
            "lineNumbers": "Each line starts with its line number and a tab."
        });
        let out = text("file_read", stored);
        assert_eq!(
            out,
            "Each line starts with its line number and a tab.\n\n\
             === src/a.ts ===\nlines: 2\n  1\tconst a = \"x\\y\";\n  2\treturn a;"
        );
        // The file's own quote and backslash, one character each, and a real tab.
        assert!(!out.contains("\\\""), "{out}");
        assert!(!out.contains("\\t"), "{out}");
    }

    #[test]
    fn a_batch_names_the_files_it_could_not_read() {
        let stored = json!({
            "success": true, "filesRead": 1, "filesError": 1, "totalFiles": 2,
            "files": [
                {"path": "a.md", "success": true, "lines": 1, "content": "1\thello\n"},
                {"path": "gone.md", "success": false, "exists": false, "error": "Failed to read gone.md"}
            ]
        });
        let out = text("file_read", stored);
        assert!(out.starts_with("filesError: 1 of 2 files could not be read\n"), "{out}");
        assert!(out.contains("=== a.md ===\nlines: 1\n1\thello\n\n=== gone.md ===\n"), "{out}");
        assert!(out.contains("success: false\nexists: false\nerror: Failed to read gone.md"), "{out}");
    }

    #[test]
    fn a_ranged_read_keeps_where_it_stopped_and_how_to_continue() {
        let stored = json!({
            "success": true, "exactRead": true, "path": "app/Big.kt",
            "fullPath": "C:\\p\\app\\Big.kt", "totalLines": 1609, "size": 78038,
            "largeFile": true, "range": {"startLine": 1, "endLine": 450},
            "truncated": true, "cappedAtMaxLines": false, "omittedLinesBefore": 0,
            "omittedLinesAfter": 1159,
            "warning": "Returned lines 1-450 of 1609. Continue with start_line/end_line.",
            "content": "  1\tpackage x\n"
        });
        let out = text("file_read", stored);
        assert_eq!(
            out,
            "=== app/Big.kt ===\ntotalLines: 1609\nrange: lines 1-450\ntruncated: true\n\
             omittedLinesAfter: 1159\n\
             warning: Returned lines 1-450 of 1609. Continue with start_line/end_line.\n\
             \x20 1\tpackage x"
        );
    }

    #[test]
    fn a_read_with_a_picture_is_left_as_stored() {
        // In front of the JSON: kept, and the JSON after it is still redrawn.
        let marker = "<aurora_image media_type=\"image/png\" src=\"C:\\i.png\"></aurora_image>";
        let stored = format!(
            "{marker}\nshot.png\n\n{}",
            json!({"success": true, "files": [{"path": "a.md", "success": true, "content": "1\thi\n"}]})
        );
        let out = model_text("file_read", &stored).expect("redrawn");
        assert!(out.starts_with(&format!("{marker}\nshot.png\n\n=== a.md ===")), "{out}");
        // Text with no JSON after it is not this module's to touch.
        assert!(model_text("file_read", marker).is_none());
    }

    #[test]
    fn a_command_result_is_how_it_ended_then_what_it_printed() {
        let stored = json!({
            "success": true, "type": "inline", "command": "git status --short",
            "intent": "read_only", "cwd": "C:\\p", "shell": "pwsh", "shellNote": null,
            "stdout": " M a.ts\r\n?? b.ts\r\n", "stderr": "", "exitCode": 0,
            "timedOut": false, "timeoutMs": 120000, "leftRunning": false, "note": null
        });
        assert_eq!(text("shell_execute", stored), "exitCode: 0\n--- stdout ---\n M a.ts\n?? b.ts");
    }

    #[test]
    fn a_failed_or_timed_out_command_says_so() {
        let stored = json!({
            "success": true, "command": "pnpm test", "shell": "bash", "stdout": "",
            "stderr": "boom\n", "exitCode": null, "timedOut": true, "timeoutMs": 120000,
            "leftRunning": true, "shellNote": "bash was not found; ran in pwsh"
        });
        assert_eq!(
            text("shell_execute", stored),
            "timedOut: true\ntimeoutMs: 120000\nleftRunning: true\n\
             shellNote: bash was not found; ran in pwsh\n--- stderr ---\nboom"
        );
        let silent = json!({"success": true, "command": "true", "stdout": "", "stderr": "", "exitCode": 0});
        assert_eq!(text("shell_execute", silent), "exitCode: 0\n(no output)");
    }

    #[test]
    fn a_command_moved_to_the_background_keeps_its_ids() {
        let stored = json!({
            "success": true, "type": "inline", "command": "pnpm dev", "detached": true,
            "processId": "toolu_shell_execute_55", "outputFile": "C:\\logs\\bg.log",
            "movedToBackgroundBy": "user", "note": "Command was manually moved to the background."
        });
        assert_eq!(
            text("shell_execute", stored),
            "detached: true\nprocessId: toolu_shell_execute_55\noutputFile: C:\\logs\\bg.log\n\
             movedToBackgroundBy: user\nnote: Command was manually moved to the background."
        );
    }

    #[test]
    fn a_log_slice_keeps_running_false() {
        let stored = json!({
            "success": true, "exactRead": true, "processId": "bg-1", "outputFile": "C:\\l.log",
            "startLine": 1, "endLine": 2, "totalLines": 2, "nextStartLine": 3,
            "running": false, "ending": "[aurora] Exited normally (code 0)", "waitedMs": 0,
            "cappedAtMaxLines": false, "cappedAtByteLimit": false,
            "output": "ready\ndone\n", "message": "Lines 1-2 of 2. The run has ended."
        });
        assert_eq!(
            text("shell_read_output", stored),
            "processId: bg-1\noutputFile: C:\\l.log\nstartLine: 1\nendLine: 2\ntotalLines: 2\n\
             nextStartLine: 3\nrunning: false\nending: [aurora] Exited normally (code 0)\n\
             message: Lines 1-2 of 2. The run has ended.\n--- output ---\nready\ndone"
        );
    }

    #[test]
    fn a_search_reads_like_ripgrep() {
        let stored = json!({
            "counts": null, "error": null, "files": null,
            "matches": [
                {"file": "src/a.rs", "lineNumber": 10, "content": "let a = \"x\";\n",
                 "beforeContext": ["fn f() {"], "afterContext": ["}"],
                 "beforeContextStartLine": 9, "afterContextStartLine": 11},
                {"file": "src/a.rs", "lineNumber": 40, "content": "let a = 2;",
                 "beforeContext": null, "afterContext": null},
                {"file": "src/b.rs", "lineNumber": 3, "content": "let a = 3;",
                 "beforeContext": null, "afterContext": null}
            ],
            "message": null, "pattern": "let a", "returned": 3, "success": true, "tool": "grep",
            "totalFiles": 2, "totalMatches": 3, "truncated": false
        });
        assert_eq!(
            text("grep", stored),
            "returned: 3\ntotalFiles: 2\ntotalMatches: 3\n\n\
             src/a.rs\n9-fn f() {\n10:let a = \"x\";\n11-}\n--\n40:let a = 2;\n\n\
             src/b.rs\n3:let a = 3;"
        );
    }

    #[test]
    fn a_search_for_files_or_counts_lists_them() {
        let files = json!({"files": ["a.rs", "b.rs"], "matches": null, "pattern": "x",
            "success": true, "tool": "grep", "totalFiles": 2});
        assert_eq!(text("grep", files), "totalFiles: 2\na.rs\nb.rs");
        let counts = json!({"counts": [{"count": 2, "file": "a.rs"}], "matches": null,
            "pattern": "x", "success": true, "tool": "grep"});
        assert_eq!(text("grep", counts), "a.rs: 2");
        let none = json!({"matches": [], "pattern": "x", "success": true, "tool": "grep",
            "message": "No matches. Check the pattern.", "totalMatches": 0});
        assert_eq!(text("grep", none), "message: No matches. Check the pattern.\ntotalMatches: 0");
    }

    #[test]
    fn a_result_moved_to_a_file_prints_its_preview_once() {
        let stored = json!({
            "success": true, "type": "inline", "command": "python big.py", "exitCode": 0,
            "fullResult": "C:\\t\\out-1-result.txt", "fullResultBytes": 23316,
            "preview": "{\n  \"stdout\": \"a\"\n…[20000 bytes in the file]…\n}",
            "note": "This result was too large to keep inline."
        });
        assert_eq!(
            text("shell_execute", stored),
            "exitCode: 0\nfullResult: C:\\t\\out-1-result.txt\nfullResultBytes: 23316\n\
             note: This result was too large to keep inline.\n--- preview ---\n\
             {\n  \"stdout\": \"a\"\n…[20000 bytes in the file]…\n}"
        );
    }

    #[test]
    fn what_it_does_not_recognise_is_sent_as_stored() {
        assert!(model_text("TaskUpdate", r#"{"success":true}"#).is_none());
        assert!(model_text("shell_execute", "Stopped by the user while this tool was running.").is_none());
        assert!(model_text("grep", "[1,2]").is_none());
    }

    fn tool_message(id: &str, content: &str, is_error: Option<bool>) -> ConversationMessage {
        ConversationMessage {
            event_id: None,
            role: MessageRole::Tool,
            blocks: vec![ContentBlock::ToolResult {
                tool_use_id: id.into(),
                content: content.into(),
                is_error,
            }],
            usage: None,
            timestamp: 0,
            attached_selected_elements: None,
            attached_prompt_chips: None,
            aurora_context: None,
            model: None,
        }
    }

    fn call(id: &str, name: &str, input: Value) -> ConversationMessage {
        ConversationMessage::assistant(
            vec![ContentBlock::ToolUse {
                id: id.into(),
                name: name.into(),
                input,
            }],
            0,
        )
    }

    fn result_of(messages: &[ConversationMessage], index: usize) -> &str {
        match &messages[index].blocks[0] {
            ContentBlock::ToolResult { content, .. } => content,
            other => panic!("expected a tool result, got {other:?}"),
        }
    }

    #[test]
    fn only_a_recognised_tools_successful_result_is_redrawn() {
        let shell = r#"{"success":true,"command":"ls","stdout":"a\n","stderr":"","exitCode":0}"#;
        let history = vec![
            call("c1", "shell_execute", json!({"command": "ls"})),
            tool_message("c1", shell, None),
            call("c2", "echo", json!({})),
            tool_message("c2", shell, None),
            call("c3", "shell_execute", json!({"command": "ls"})),
            tool_message("c3", shell, Some(true)),
            // Its call was summarised away: nothing says which tool it was.
            tool_message("c9", shell, None),
        ];
        let view = render_tool_results(history.clone());
        assert_eq!(result_of(&view, 1), "exitCode: 0\n--- stdout ---\na");
        assert_eq!(result_of(&view, 3), shell);
        assert_eq!(result_of(&view, 5), shell);
        assert_eq!(result_of(&view, 6), shell);
        // The same history renders the same bytes every time.
        let again = render_tool_results(history);
        assert_eq!(result_of(&again, 1), result_of(&view, 1));
    }

    /// Records the tool results each request carries.
    struct RecordingApi {
        script: Mutex<Vec<TurnUsage>>,
        results_seen: Mutex<Vec<Vec<String>>>,
    }

    #[async_trait]
    impl StreamingApiClient for RecordingApi {
        async fn stream(
            &self,
            request: ApiRequest<'_>,
            _event_sink: mpsc::Sender<AssistantEvent>,
            _cancel_token: CancellationToken,
        ) -> Result<TurnUsage, ApiError> {
            let results = request
                .messages
                .iter()
                .flat_map(|message| message.blocks.iter())
                .filter_map(|block| match block {
                    ContentBlock::ToolResult { content, .. } => Some(content.clone()),
                    _ => None,
                })
                .collect();
            self.results_seen.lock().expect("seen").push(results);
            let mut script = self.script.lock().expect("script");
            if script.is_empty() {
                return Err(ApiError::Provider("script exhausted".into()));
            }
            Ok(script.remove(0))
        }
    }

    struct FixedTool {
        name: &'static str,
        response: String,
    }

    #[async_trait]
    impl crate::agent_runtime::tool_executor::ToolExecutor for FixedTool {
        fn name(&self) -> &str {
            self.name
        }
        fn schema(&self) -> crate::agent_runtime::api_client::ToolSchema {
            crate::agent_runtime::api_client::ToolSchema {
                name: self.name.into(),
                description: "fixed".into(),
                input_schema: json!({"type": "object"}),
            }
        }
        async fn execute(&self, _input: Value, _ctx: &ToolContext) -> Result<String, ToolError> {
            Ok(self.response.clone())
        }
    }

    fn reply(message: ConversationMessage, stop_reason: &str) -> TurnUsage {
        TurnUsage {
            usage: TokenUsage {
                input_tokens: 5,
                output_tokens: 7,
                cache_creation_input_tokens: None,
                cache_read_input_tokens: None,
                estimated: None,
                cost_usd: None,
            },
            stop_reason: stop_reason.into(),
            assistant_message: message,
            notices: Vec::new(),
        }
    }

    /// The whole path: the request after a tool ran carries the text, and the
    /// transcript the window reads still holds the tool's JSON.
    #[tokio::test]
    async fn the_request_carries_text_and_the_transcript_keeps_the_json() {
        let stored = json!({
            "success": true, "command": "git status", "stdout": "clean\r\n", "stderr": "",
            "exitCode": 0, "timedOut": false
        })
        .to_string();
        let api = Arc::new(RecordingApi {
            script: Mutex::new(vec![
                reply(call("call-1", "shell_execute", json!({"command": "git status"})), "tool_use"),
                reply(
                    ConversationMessage::assistant(vec![ContentBlock::Text { text: "done".into() }], 0),
                    "end_turn",
                ),
            ]),
            results_seen: Mutex::new(Vec::new()),
        });
        let tools = Arc::new(ToolRegistry::new());
        tools.register(Arc::new(FixedTool {
            name: "shell_execute",
            response: stored.clone(),
        }));
        let runtime = ConversationRuntime::new(api.clone(), tools, RuntimeConfig::default());
        let mut session = Session::new("t");
        let (tx, _rx) = mpsc::channel(64);
        runtime
            .run_turn(
                &mut session,
                ConversationMessage::user_text("status?", 0),
                tx,
                CancellationToken::new(),
            )
            .await
            .expect("turn");

        let seen = api.results_seen.lock().expect("seen");
        assert_eq!(seen.len(), 2);
        assert!(seen[0].is_empty());
        assert_eq!(seen[1], vec!["exitCode: 0\n--- stdout ---\nclean".to_string()]);

        let kept = session
            .messages()
            .iter()
            .flat_map(|message| message.blocks.iter())
            .find_map(|block| match block {
                ContentBlock::ToolResult { content, .. } => Some(content.clone()),
                _ => None,
            })
            .expect("a stored result");
        assert_eq!(kept, stored);
    }
}
