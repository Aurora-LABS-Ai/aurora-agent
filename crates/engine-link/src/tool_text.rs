//! A tool call as a short label and one line, never its raw name or JSON.
//! The same wording as the terminal app (`terminal_app/transcript.rs`).

use std::path::Path;

use serde_json::Value;

/// The longest summary line handed to the window.
const MAX_SUMMARY: usize = 160;

/// Checklist calls get no row: the checklist is not part of the transcript.
pub fn is_hidden(name: &str, input: &Value) -> bool {
    let name = if name == "call_tool" { text(input, "name") } else { name };
    matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList")
}

/// The row's label ("Read", "Run") and its one-line summary.
pub fn label(name: &str, input: &Value) -> (String, String) {
    let s = |key: &str| text(input, key);
    let (label, summary) = match name {
        "file_read" => ("Read", files(input)),
        "file_write" => ("Write", base_name(s("path"))),
        "file_edit" => ("Edit", edited(input)),
        "shell_execute" | "shell_spawn" => ("Run", s("command").to_string()),
        "terminal" => ("Terminal", s("command").to_string()),
        "grep" => ("Search", s("pattern").to_string()),
        "glob" => ("Find", s("pattern").to_string()),
        "code" => {
            let about = [s("name"), s("query")].into_iter().find(|t| !t.is_empty());
            let about = about.map_or_else(|| base_name(s("path")), str::to_string);
            ("Code", format!("{} {about}", s("op")))
        }
        "move_path" => ("Move", base_name(s("source"))),
        "delete_path" => ("Delete", base_name(s("path"))),
        "folder_create" => ("Folder", s("path").to_string()),
        "workspace_tree" => ("List", if matches!(s("path"), "" | ".") { "project".into() } else { s("path").into() }),
        "auroro_websearch" => ("Web", s("query").to_string()),
        "tool_search" => ("Tools", s("query").to_string()),
        "shell_read_output" => ("Output", String::new()),
        "shell_kill" => ("Stop", String::new()),
        "chapter" => ("Chapter", s("title").to_string()),
        "call_tool" => return label(s("name"), &input["arguments"]),
        "design_guidelines" | "canvas_guidelines" | "transcript_guidelines" | "phone_guidelines" => {
            ("Guide", name.trim_end_matches("_guidelines").to_string())
        }
        other => {
            let (label, rest) = if let Some(rest) = other.strip_prefix("mcp_") {
                ("MCP", rest)
            } else if let Some(rest) = other.strip_prefix("browser_") {
                ("Browser", rest)
            } else {
                ("Tool", other)
            };
            (label, rest.replace('_', " "))
        }
    };
    (label.to_string(), one_line(&summary))
}

/// Whether a result means the call failed: flagged by the engine, or a
/// command that ran and exited with a code other than 0.
pub fn failed(content: &str, is_error: bool) -> bool {
    if is_error {
        return true;
    }
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(content) else { return false };
    fields.get("success").and_then(Value::as_bool) == Some(false)
        || fields.get("exitCode").and_then(Value::as_i64).is_some_and(|code| code != 0)
}

pub fn one_line(raw: &str) -> String {
    let line = raw.trim().lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(MAX_SUMMARY) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_string(),
    }
}

fn text<'a>(input: &'a Value, key: &str) -> &'a str {
    input[key].as_str().unwrap_or_default()
}

fn base_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `file_read` takes one file or several, written as `path` or `paths`, a
/// string, a list, or a list flattened into a string.
fn files(input: &Value) -> String {
    let mut files: Vec<String> = Vec::new();
    for key in ["path", "paths"] {
        match &input[key] {
            Value::String(raw) => match serde_json::from_str::<Vec<String>>(raw) {
                Ok(list) => files.extend(list),
                Err(_) => files.push(raw.clone()),
            },
            Value::Array(list) => files.extend(
                list.iter().filter_map(|e| e.as_str().or_else(|| e["path"].as_str())).map(str::to_string),
            ),
            _ => {}
        }
    }
    files.retain(|f| !f.trim().is_empty());
    files.dedup();
    names(&files)
}

fn edited(input: &Value) -> String {
    let top = text(input, "path");
    let mut found: Vec<String> = ["edits", "replacements"]
        .iter()
        .find_map(|key| input[*key].as_array())
        .map(|edits| {
            edits.iter().map(|e| e["path"].as_str().filter(|p| !p.is_empty()).unwrap_or(top).to_string()).collect()
        })
        .unwrap_or_default();
    if found.is_empty() {
        found.push(top.to_string());
    }
    found.retain(|f| !f.is_empty());
    found.dedup();
    names(&found)
}

fn names(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [one] => base_name(one),
        [first, second] => format!("{}, {}", base_name(first), base_name(second)),
        [first, second, rest @ ..] => {
            format!("{}, {} and {} more", base_name(first), base_name(second), rest.len())
        }
    }
}
