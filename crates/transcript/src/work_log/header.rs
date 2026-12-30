//! The card's words and numbers (`header-text.ts`, `card-speed.ts`,
//! `arrival.ts`, `activity.ts`). Pure.

use std::collections::HashSet;

use super::model::{Call, Row};
use super::split::{Part, Tally};

/// A call that started this long ago is history, not an arrival.
pub const ARRIVAL_WINDOW_MS: i64 = 800;
/// Under a second of writing is too little to call a speed.
const MIN_WRITING_MS: u64 = 1000;

/// New: the turn is running and the call has not started, or started just now.
pub fn is_arriving(started_ms: Option<i64>, running: bool, now_ms: i64) -> bool {
    running && started_ms.is_none_or(|at| now_ms - at < ARRIVAL_WINDOW_MS)
}

/// `<0.1s`, `0.4s`, `14s`, `8m 25s`, `1h 2m`.
pub fn worked(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 50 {
        return "<0.1s".into();
    }
    if ms < 1000 {
        return format!("{:.1}s", ms as f64 / 1000.0);
    }
    let seconds = (ms + 500) / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return match seconds % 60 {
            0 => format!("{minutes}m"),
            s => format!("{minutes}m {s}s"),
        };
    }
    match minutes % 60 {
        0 => format!("{}h", minutes / 60),
        m => format!("{}h {m}m", minutes / 60),
    }
}

/// "73 thoughts · 144 calls · 29 files read · 99 commands", zeros left out.
pub fn tally_line(tally: &Tally) -> String {
    [
        (tally.thoughts, "thought", "thoughts"),
        (tally.calls, "call", "calls"),
        (tally.reads, "file read", "files read"),
        (tally.commands, "command", "commands"),
    ]
    .into_iter()
    .filter(|&(n, _, _)| n > 0)
    .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A string argument of a call, also while the arguments are still arriving: only
/// a value whose closing quote has come is read.
pub fn argument(args: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut from = 0;
    while let Some(found) = args[from..].find(&needle) {
        let after = from + found + needle.len();
        let rest = args[after..].trim_start();
        if let Some(rest) = rest.strip_prefix(':') {
            let rest = rest.trim_start().trim_start_matches('[').trim_start();
            return rest.strip_prefix('"').and_then(string_value);
        }
        from = after;
    }
    None
}

/// Every value of `key`, wherever it stands in the arguments. A key inside a
/// string is not one: its quotes are escaped there.
pub(crate) fn arguments(args: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    args.match_indices(&needle)
        .filter_map(|(at, _)| {
            let rest = args[at + needle.len()..].trim_start().strip_prefix(':')?;
            rest.trim_start().strip_prefix('"').and_then(string_value)
        })
        .collect()
}

fn string_value(rest: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return (!out.trim().is_empty()).then(|| out.trim().to_string()),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn clip(text: &str, max: usize) -> String {
    let text = text.lines().next().unwrap_or_default();
    if text.chars().count() > max {
        let cut: String = text.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        text.to_string()
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path)
}

/// The names of several files: with its folder where another has the same
/// ("app/mod.rs", "ui/mod.rs").
pub(crate) fn names(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .map(|path| {
            let name = base_name(path);
            let twice = paths.iter().filter(|other| base_name(other) == name).count() > 1;
            let mut parts = path.rsplit(['/', '\\']).filter(|part| !part.is_empty());
            match (parts.next(), parts.next()) {
                (Some(name), Some(folder)) if twice => format!("{folder}/{name}"),
                _ => name.to_string(),
            }
        })
        .collect()
}

fn gerund(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "file_read" | "multi_file_read" => "Reading",
        "file_write" => "Writing",
        "file_create" | "folder_create" => "Creating",
        "file_edit" | "search_replace" | "multi_search_replace" | "file_patch" => "Editing",
        "move_path" | "folder_move" => "Moving",
        "delete_path" | "file_delete" | "folder_delete" => "Deleting",
        "grep" => "Searching",
        "glob" => "Finding",
        "shell_execute" => "Running",
        "shell_spawn" => "Starting",
        "auroro_websearch" => "Searching the web for",
        "plan_write" => "Writing the plan",
        "ask_question" => "Waiting for your answer",
        "present_artifact" => "Presenting",
        "browser_navigate" => "Browsing to",
        "browser_click" => "Clicking",
        "browser_screenshot" => "Capturing",
        _ => return None,
    })
}

/// A call's row title.
pub fn title(call: &Call) -> String {
    tool_title(&call.tool, &call.label)
}

/// How a tool is named in a row, as today (`tool-display.ts`), so the chat and a
/// sub-agent's preview read the same. `label` is the engine's short word for a
/// tool not listed here; pass "" when there is none.
pub fn tool_title(tool: &str, label: &str) -> String {
    let known = match tool {
        "file_read" | "multi_file_read" => "Read",
        "file_write" => "Write",
        "file_edit" | "file_patch" | "search_replace" | "multi_search_replace" => "Edit",
        "file_create" => "Create",
        "move_path" | "folder_move" => "Move",
        "delete_path" | "file_delete" | "folder_delete" => "Delete",
        "grep" => "Search",
        "glob" => "Find",
        "shell_execute" => "Run Command",
        "shell_spawn" => "Start Background Process",
        "shell_notify" => "Notify When Done",
        "shell_list_processes" => "List Running Processes",
        "auroro_websearch" => "Web Search",
        "TaskCreate" => "Add Task",
        "TaskUpdate" => "Update Task",
        "TaskList" => "Task List",
        "spawn_agent" => "Start agent",
        "send_message" => "Message agent",
        "get_task_output" => "Check agent",
        "stop_agent" => "Stop agent",
        "list_models" => "List models",
        "message_parent" => "Message parent",
        "submit_report" => "Submit report",
        "terminal" => "Terminal",
        "tool_search" => "Find Tools",
        "chapter" => "Name This Part",
        "plan_write" => "Write Plan",
        "plan_read" => "Read Plan",
        "plan_step_update" => "Plan Progress",
        "workspace_tree" => "Inspect Workspace",
        "ask_question" => "Ask the User",
        "present_artifact" => "Present on Canvas",
        "read_artifact" => "Read Canvas Source",
        "canvas_screenshot" => "Screenshot Canvas",
        "generate_image" => "Image Tools",
        "generate_video" => "Video Tools",
        "recall" => "Search Past Chats",
        "remember" => "Remember",
        "canvas_guidelines" => "Read Canvas Guidelines",
        "browser_open" => "Open Browser",
        "browser_close" => "Close Browser",
        "browser_navigate" => "Browse to URL",
        "browser_click" => "Click Element",
        "browser_fill" => "Fill Field",
        "browser_type" => "Type Keystrokes",
        "browser_scroll" => "Scroll Page",
        "browser_screenshot" => "Screenshot Page",
        "browser_get_console_logs" => "Read Console Logs",
        "browser_page_outline" => "Map Page Elements",
        "browser_inspect_element" => "Inspect Element State",
        "browser_wait_for" => "Wait for Page",
        "browser_evaluate" => "Run JavaScript",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    if !label.is_empty() && label != "Tool" && !tool.starts_with("mcp_") {
        return label.to_string();
    }
    tool.split(['_', '-'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a read came to: "preview_mode.dart · 77 lines", or for several files
/// "4 files · 396 lines · 1 failed". `None` until the result says.
fn read_detail(call: &Call) -> Option<String> {
    let result: serde_json::Value = serde_json::from_str(call.result.as_deref()?).ok()?;
    let files = match result.get("files").and_then(serde_json::Value::as_array) {
        Some(files) => files.iter().collect(),
        None => vec![&result],
    };
    // One of several says its lines; a single file says only how long the whole
    // of it is (`totalLines`), so what was read of it is counted, as today.
    let lines: Vec<u64> = files
        .iter()
        .filter_map(|file| {
            let read = || file.get("content")?.as_str().filter(|text| !text.is_empty()).map(|text| text.lines().count() as u64);
            file.get("lines").and_then(serde_json::Value::as_u64).or_else(read)
        })
        .collect();
    let failed = files
        .iter()
        .filter(|file| file.get("error").is_some_and(|e| !e.is_null()))
        .count();
    let total: u64 = lines.iter().sum();
    let count = match files.as_slice() {
        [one] => base_name(one.get("path")?.as_str()?).to_string(),
        many => format!("{} files", many.len()),
    };
    let mut words = vec![count];
    if !lines.is_empty() {
        words.push(format!("{total} {}", if total == 1 { "line" } else { "lines" }));
    }
    if failed > 0 {
        words.push(format!("{failed} failed"));
    }
    Some(words.join(" \u{00b7} "))
}

/// The short detail beside the title.
pub fn detail(call: &Call) -> String {
    let args = &*call.args;
    // Never the command itself: the row is a label, and opening it shows what
    // was run ("Run Command · bash", Alvan, 2026-10-07 and 2026-12-29).
    if matches!(call.tool.as_str(), "shell_execute" | "shell_spawn" | "terminal") {
        return argument(args, "shell").unwrap_or_default();
    }
    if matches!(call.tool.as_str(), "file_read" | "multi_file_read") {
        if let Some(words) = read_detail(call) {
            return words;
        }
    }
    let path = ["path", "file_path", "target", "source"]
        .iter()
        .find_map(|key| argument(args, key));
    if let Some(path) = path {
        return base_name(&path).to_string();
    }
    ["pattern", "query", "command", "url", "title", "selector", "message", "summary"]
        .iter()
        .find_map(|key| argument(args, key))
        .map(|text| clip(&text, 60))
        .unwrap_or_else(|| clip(&call.summary, 80))
}

/// What the turn is doing now, from the card's newest row.
pub fn now_doing(rows: &[Row], work: &[usize]) -> String {
    for &at in work.iter().rev() {
        let call = match &rows[at] {
            Row::Tools { calls, .. } => calls.last(),
            Row::Canvas { call, .. } => Some(call),
            Row::Chapter { title, .. } => return title.clone(),
            Row::Thinking { .. } => return "Thinking".into(),
            _ => continue,
        };
        let Some(call) = call else { break };
        let subject = match call.tool.as_str() {
            "shell_execute" | "shell_spawn" => {
                argument(&call.args, "command").map(|c| format!("`{}`", clip(&c, 44)))
            }
            "grep" | "glob" => {
                argument(&call.args, "pattern").map(|p| format!("\"{}\"", clip(&p, 32)))
            }
            _ => {
                let detail = detail(call);
                (!detail.is_empty()).then(|| clip(&detail, 48))
            }
        };
        return match (gerund(&call.tool), subject) {
            (Some(verb), Some(subject)) => format!("{verb} {subject}"),
            (Some(verb), None) => format!("{verb}…"),
            (None, _) => title(call),
        };
    }
    // The title already says "Working".
    String::new()
}

/// What one request to the model wrote, and after how many of the turn's events
/// it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub events: usize,
    pub output_tokens: u32,
    pub ms: u64,
    pub estimated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    pub tokens_per_second: f64,
    pub estimated: bool,
}

impl Speed {
    /// "134 tok/s", with a `~` when a count is Aurora's estimate.
    pub fn words(self) -> String {
        format!(
            "{}{} tok/s",
            if self.estimated { "~" } else { "" },
            (self.tokens_per_second.round() as u64).max(1)
        )
    }
}

/// How fast the model wrote the work of each card, in the order of the cards.
/// `event_ids` are the turn's events in order: a thought's, a text's or a
/// chapter's row id, or a call's id. A request counts for one card only.
pub fn card_speeds(
    rows: &[Row],
    parts: &[Part],
    event_ids: &[String],
    requests: &[Request],
) -> Vec<Option<Speed>> {
    let index = |id: &str| event_ids.iter().position(|e| e == id);
    let mut claimed = HashSet::new();
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Card { work, .. } => Some(work),
            Part::Row(_) => None,
        })
        .map(|work| {
            let (mut tokens, mut ms, mut estimated) = (0u64, 0u64, false);
            let mut claim = |event: Option<usize>| {
                let Some(event) = event else { return };
                let Some(at) = requests.iter().position(|r| r.events > event) else {
                    return;
                };
                if claimed.insert(at) {
                    tokens += u64::from(requests[at].output_tokens);
                    ms += requests[at].ms;
                    estimated |= requests[at].estimated;
                }
            };
            for &at in work {
                match &rows[at] {
                    Row::Tools { calls, .. } => {
                        for call in calls {
                            claim(index(&call.id));
                        }
                    }
                    Row::Canvas { call, .. } => claim(index(&call.id)),
                    row => claim(index(row.id())),
                }
            }
            (tokens > 0 && ms >= MIN_WRITING_MS).then(|| Speed {
                tokens_per_second: tokens as f64 / (ms as f64 / 1000.0),
                estimated,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "header_tests.rs"]
mod tests;
