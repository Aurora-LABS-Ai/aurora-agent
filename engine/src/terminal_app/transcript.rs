//! The chat as the terminal shows it: each turn is your message, one work
//! card of steps, and the answer (layout 01 of
//! `Documents/aurora-terminal-chat-designs.html`, Alvan's pick 2026-12-09).
//!
//! Built from the engine's live events (`AssistantEvent`, read as JSON by its
//! `type`). A step is a one-line label, "Edit  wordmark.rs  +1 −1", whose
//! detail (a diff, a command's output) opens on a click or Enter, like the
//! window's tool rows: a label first, the detail only when asked for.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::paint::plain;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: String,
    /// "Read", "Edit", "Run", "Search", "Thought", or the tool's own name.
    /// Two are not tool calls: [`NOTE`] (Aurora's words between steps) and
    /// [`YOU`] (a message of yours that went into the running turn).
    pub kind: String,
    pub label: String,
    /// Lines added and removed, for an edit.
    pub change: Option<(usize, usize)>,
    /// What opens under the row: diff lines start with '+', '-' or ' '.
    pub detail: Vec<String>,
    pub outcome: Outcome,
    pub started: Instant,
    /// How long it ran. `None` while it runs, and for a step read back from a
    /// saved chat, where the time was never kept: no clock is drawn then.
    pub took: Option<Duration>,
    pub open: bool,
    /// A short fact that came back with the result, drawn quietly after the
    /// label: "77 lines" for a read.
    pub fact: Option<String>,
    /// The engine has started running it. A call the model made that is
    /// still behind another one (a read after a long command) has not.
    pub begun: bool,
    /// For a [`CHAPTER`]: its rows are put away.
    pub folded: bool,
}

/// The agent naming the part of the work it is starting (the `chapter`
/// tool): a heading over the rows that follow, up to the next one.
pub const CHAPTER: &str = "Chapter";
/// Words Aurora wrote between steps.
pub const NOTE: &str = "Note";
/// A message the user sent while the turn ran.
pub const YOU: &str = "You";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnState {
    Running,
    Done,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub turn_id: String,
    pub user: String,
    pub pictures: usize,
    pub steps: Vec<Step>,
    /// The words after the last step: the answer.
    pub answer: String,
    pub state: TurnState,
    pub started: Instant,
    pub took: Option<Duration>,
    /// The work card folded to its title.
    pub folded: bool,
    /// Tokens in the last request the model answered (what it read and what
    /// it wrote): how full the conversation is after this turn.
    pub context_tokens: Option<u32>,
    /// The largest usage reading of the request now streaming.
    request_tokens: u32,
}

/// How many lines of a step are kept: what its reader ("show all") can show.
/// Opened in the chat, a step shows only a few of them (`chat::OPEN_LINES`).
/// The whole of a longer one is in the chat's files and in the desktop app.
const DETAIL_LINES: usize = 400;
const THOUGHT_LINES: usize = 400;
const DIFF_LINES: usize = 400;

impl Turn {
    pub fn new(turn_id: &str, user: &str, pictures: usize) -> Self {
        Self {
            turn_id: turn_id.to_string(),
            user: plain(user),
            pictures,
            steps: Vec::new(),
            answer: String::new(),
            state: TurnState::Running,
            started: Instant::now(),
            took: None,
            folded: false,
            context_tokens: None,
            request_tokens: 0,
        }
    }

    /// How long the turn has run, or ran. `None` for a turn from a saved chat
    /// whose time cannot be told from its messages.
    pub fn elapsed(&self) -> Option<Duration> {
        match self.state {
            TurnState::Running => Some(self.started.elapsed()),
            _ => self.took,
        }
    }

    /// Words written before a step (or a message of the user's) were
    /// narration, not the answer: they become a note in the card, so the
    /// answer is only what comes after the last step.
    fn narration_to_note(&mut self) {
        let said = std::mem::take(&mut self.answer);
        if !said.trim().is_empty() {
            let mut note = Step::new(&format!("note-{}", self.steps.len()), NOTE, said.trim());
            note.finish(false);
            note.took = None;
            self.steps.push(note);
        }
    }

    /// A row that is words, not a tool call.
    fn say(&mut self, kind: &str, text: &str) {
        self.narration_to_note();
        let mut step = Step::new(&format!("{}-{}", kind.to_lowercase(), self.steps.len()), kind, text.trim());
        step.finish(false);
        step.took = None;
        self.steps.push(step);
    }

    /// Fold one engine event into the turn.
    pub fn apply(&mut self, event: &Value) {
        let text = |key: &str| event[key].as_str().unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            // A retried stream starts again from the top: what it had
            // written is drawn again, so drop it here (as the window does).
            "partial_reply_discarded" => self.answer.clear(),
            "thinking" => {
                let chunk = text("text");
                match self.steps.last_mut() {
                    Some(step) if step.kind == "Thought" && step.outcome == Outcome::Running => {
                        append_lines(&mut step.detail, chunk);
                        // A very long thought keeps its newest lines.
                        let extra = step.detail.len().saturating_sub(THOUGHT_LINES);
                        step.detail.drain(..extra);
                    }
                    _ => {
                        self.close_thought();
                        let mut step = Step::new(&format!("thought-{}", self.steps.len()), "Thought", "");
                        append_lines(&mut step.detail, chunk);
                        self.steps.push(step);
                    }
                }
            }
            "text_delta" => {
                self.close_thought();
                self.answer.push_str(text("delta"));
            }
            "tool_use" | "tool_execution_start" => {
                self.close_thought();
                let id = text("id");
                // The engine starts it now: its clock counts from here, not
                // from when the model asked for it.
                let starts = event["type"] == "tool_execution_start";
                if let Some(step) = self.steps.iter_mut().find(|s| s.id == id) {
                    if starts && !step.begun && step.outcome == Outcome::Running {
                        step.begun = true;
                        step.started = Instant::now();
                    }
                    return;
                }
                self.narration_to_note();
                if has_no_row(text("name"), &event["input"]) {
                    return;
                }
                let mut step = step_for(id, text("name"), &event["input"]);
                step.begun = starts;
                if step.kind == CHAPTER {
                    self.close_chapter();
                }
                self.steps.push(step);
            }
            "tool_execution_result" => {
                let id = text("id");
                if let Some(step) = self.steps.iter_mut().find(|s| s.id == id) {
                    let failed = event["is_error"].as_bool().unwrap_or(false);
                    step.take_result(text("content"), failed);
                }
            }
            // A message that went into the running turn at a tool boundary:
            // the user's own (sent while Aurora worked), or Aurora's report
            // of a background command or a sub-agent ending.
            "queued_message_injected" => {
                let kind = if event["origin"].as_str().unwrap_or("user") == "user" { YOU } else { NOTE };
                self.say(kind, text("text"));
            }
            // A new request to the model: its usage is counted from nothing.
            "stream_attempt_started" => self.request_tokens = 0,
            // The engine's own measure of a request
            // (`conversation::tokens::measured_context_tokens`): everything
            // the model read, cached or not, and what it wrote. A provider
            // may report a request's usage in parts, so the largest reading
            // of the request stands.
            "usage" => {
                let n = |key: &str| event[key].as_u64().unwrap_or(0);
                let total = n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens") + n("output_tokens");
                self.request_tokens = self.request_tokens.max(total.min(u64::from(u32::MAX)) as u32);
                if self.request_tokens > 0 {
                    self.context_tokens = Some(self.request_tokens);
                }
            }
            "context_reading" => {
                if let Some(used) = event["used_tokens"].as_u64().filter(|used| *used > 0) {
                    self.context_tokens = Some(used.min(u64::from(u32::MAX)) as u32);
                }
            }
            "compaction_completed" => {
                let k = |key: &str| event[key].as_u64().unwrap_or(0) / 1_000;
                self.say(NOTE, &format!("Context summarised: {}k → {}k tokens", k("before_tokens"), k("after_tokens")));
                self.context_tokens = event["after_tokens"].as_u64().map(|t| t.min(u64::from(u32::MAX)) as u32);
            }
            "error" => {
                if !event["recoverable"].as_bool().unwrap_or(true) {
                    self.answer.push_str(&format!("\n{}", text("message")));
                }
            }
            _ => {}
        }
    }

    fn close_thought(&mut self) {
        if let Some(step) = self.steps.last_mut().filter(|s| s.kind == "Thought" && s.outcome == Outcome::Running) {
            step.finish(false);
        }
    }

    /// The open chapter ends here (the next one starts, or the turn ends):
    /// how long the work under it took is known now.
    fn close_chapter(&mut self) {
        if let Some(chapter) = self.steps.iter_mut().rev().find(|s| s.kind == CHAPTER).filter(|s| s.took.is_none()) {
            chapter.took = Some(chapter.started.elapsed());
        }
    }

    /// A running step that waits behind an earlier one that is still
    /// running: the engine has not started it yet.
    pub fn waits(&self, i: usize) -> bool {
        self.steps.get(i).is_some_and(|step| step.outcome == Outcome::Running && !step.begun && step.kind != "Thought")
            && self.steps[..i].iter().any(|earlier| earlier.outcome == Outcome::Running && earlier.is_work())
    }

    /// The command running now that can be moved to the background: its
    /// call's id.
    pub fn running_command(&self) -> Option<&str> {
        self.steps.iter().find(|s| s.kind == "Run" && s.outcome == Outcome::Running).map(|s| s.id.as_str())
    }

    /// The turn ended: anything still running ends with it.
    pub fn end(&mut self, state: TurnState) {
        self.close_chapter();
        let failed = !matches!(state, TurnState::Done);
        for step in self.steps.iter_mut().filter(|s| s.outcome == Outcome::Running) {
            step.finish(failed && step.kind != "Thought");
        }
        self.took = Some(self.started.elapsed());
        self.state = state;
    }
}

/// A saved chat as the turns the screen draws: the same rows a live turn
/// builds from its events, from the messages `thread_load` hands the window
/// (already cleaned for display: no context blocks, no runtime notes).
///
/// Every card comes folded, as the window shows finished work. Steps carry no
/// clock: how long each took was never saved.
pub fn from_saved(messages: &[crate::db::Message]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    // When the turn's first and newest messages were written, for its clock.
    let mut span: Option<(i64, i64)> = None;
    let stamp = |m: &crate::db::Message| chrono::DateTime::parse_from_rfc3339(&m.timestamp).ok().map(|t| t.timestamp_millis());
    let close = |turns: &mut Vec<Turn>, span: &mut Option<(i64, i64)>| {
        if let (Some(turn), Some((from, to))) = (turns.last_mut(), span.take()) {
            turn.took = u64::try_from(to - from).ok().filter(|ms| *ms > 0).map(Duration::from_millis);
        }
    };
    for (n, message) in messages.iter().enumerate() {
        let starts_turn = matches!(message.role.as_str(), "user" | "process" | "agent_report");
        if starts_turn || turns.is_empty() {
            close(&mut turns, &mut span);
            let (words, pictures) = if starts_turn {
                let words = crate::agent_runtime::title::strip_aurora_image_blocks(&message.content);
                (words.trim().to_string(), message.content.matches("<aurora_image").count())
            } else {
                (String::new(), 0)
            };
            let mut turn = Turn::new(&format!("saved-{n}"), &words, pictures);
            turn.state = TurnState::Done;
            turn.folded = true;
            turns.push(turn);
        }
        if let Some(at) = stamp(message) {
            span = Some((span.map_or(at, |(from, _)| from), at));
        }
        let Some(turn) = turns.last_mut() else { continue };
        match message.role.as_str() {
            "assistant" => turn.absorb_saved(message),
            "notice" => turn.say(NOTE, &message.content),
            "compaction" => {
                let facts: Value = serde_json::from_str(&message.content).unwrap_or(Value::Null);
                let k = |key: &str| facts[key].as_u64().unwrap_or(0) / 1_000;
                turn.say(NOTE, &format!("Context summarised: {}k → {}k tokens", k("beforeTokens"), k("afterTokens")));
            }
            _ => {}
        }
    }
    close(&mut turns, &mut span);
    turns
}

impl Turn {
    /// One saved assistant message, in the order its parts were written.
    fn absorb_saved(&mut self, message: &crate::db::Message) {
        let calls = message.tool_calls.as_deref().unwrap_or_default();
        let call = |turn: &mut Turn, id: &str| {
            let Some(call) = calls.iter().find(|c| c.id == id) else { return };
            turn.narration_to_note();
            let input: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
            if has_no_row(&call.name, &input) {
                return;
            }
            let mut step = step_for(&call.id, &call.name, &input);
            match call.result.as_deref() {
                Some(result) => match result.strip_prefix("[error] ") {
                    Some(error) => step.take_result(error, true),
                    None => step.take_result(result, false),
                },
                None if step.kind == CHAPTER => {}
                // No result on disk: the call never came back.
                None => step.finish(true),
            }
            step.took = None;
            turn.steps.push(step);
        };
        let thought = |turn: &mut Turn, text: &str, took: Option<u64>| {
            let mut step = Step::new(&format!("thought-{}", turn.steps.len()), "Thought", "");
            append_lines(&mut step.detail, text);
            step.finish(false);
            step.took = took.map(Duration::from_millis);
            turn.steps.push(step);
        };
        let words = |turn: &mut Turn, text: &str| {
            if !turn.answer.is_empty() {
                turn.answer.push('\n');
            }
            turn.answer.push_str(text);
        };
        match message.timeline.as_ref().and_then(Value::as_array) {
            Some(entries) => {
                for entry in entries {
                    let text = entry["text"].as_str().unwrap_or_default();
                    match entry["kind"].as_str().unwrap_or_default() {
                        "thinking" => thought(self, text, entry["durationMs"].as_u64()),
                        "content" => words(self, text),
                        "tool" => call(self, entry["id"].as_str().unwrap_or_default()),
                        "user_injection" => self.say(YOU, text),
                        "process_beat" => self.say(NOTE, text),
                        "agent_report" => {
                            let name = entry["name"].as_str().unwrap_or("Agent");
                            self.say(NOTE, &format!("{name}: {}", entry["summary"].as_str().unwrap_or_default()));
                        }
                        "image" => self.say(NOTE, &format!("Picture: {}", entry["prompt"].as_str().unwrap_or_default())),
                        _ => {}
                    }
                }
            }
            // An old message with no order kept: thought, words, then calls.
            None => {
                if let Some(text) = message.thinking.as_deref().filter(|t| !t.is_empty()) {
                    thought(self, text, None);
                }
                if !message.content.is_empty() {
                    words(self, &message.content);
                }
                for c in calls {
                    call(self, &c.id);
                }
            }
        }
        if let Some(usage) = &message.usage {
            let total = u64::from(usage.input_tokens)
                + u64::from(usage.cache_creation_input_tokens.unwrap_or(0))
                + u64::from(usage.cache_read_input_tokens.unwrap_or(0))
                + u64::from(usage.output_tokens);
            if total > 0 {
                self.context_tokens = Some(total.min(u64::from(u32::MAX)) as u32);
            }
        }
    }
}

impl Step {
    fn new(id: &str, kind: &str, label: &str) -> Self {
        Self {
            id: id.to_string(),
            kind: kind.to_string(),
            label: plain(label),
            change: None,
            detail: Vec::new(),
            outcome: Outcome::Running,
            started: Instant::now(),
            took: None,
            open: false,
            fact: None,
            begun: false,
            folded: false,
        }
    }

    /// A finished thought too short to have a clock: it gets no row of its
    /// own (a card full of bare "Thought" rows said nothing).
    pub fn is_passing_thought(&self) -> bool {
        self.kind == "Thought" && self.outcome == Outcome::Done && !self.open && self.took.is_none_or(|took| took.as_secs() < 1)
    }

    /// Whether this row is one of the agent's steps: a tool call or a
    /// thought, and not its words, yours, or a heading.
    pub fn is_work(&self) -> bool {
        self.kind != NOTE && self.kind != YOU && self.kind != CHAPTER
    }

    fn finish(&mut self, failed: bool) {
        self.outcome = if failed { Outcome::Failed } else { Outcome::Done };
        self.took = Some(self.started.elapsed());
    }

    /// The tool came back: keep what it said, made readable, and mark how it
    /// went. An edit keeps its diff (what it changed says more than the
    /// tool's "ok"), unless it failed: then the reason is what to read.
    fn take_result(&mut self, content: &str, flagged_failed: bool) {
        // A heading has nothing to open and no outcome of its own.
        if self.kind == CHAPTER {
            return;
        }
        let failed = flagged_failed || says_failed(content);
        if self.kind == "Read" {
            let (lines, failed_files) = read_counts(content);
            self.fact = read_fact(lines, failed_files);
        }
        // A command that failed says how: "exit 1".
        if self.kind == "Run" && failed {
            self.fact = exit_code(content).map(|code| format!("exit {code}"));
        }
        if self.kind != "Edit" || failed {
            self.detail = first_lines(&readable(content), DETAIL_LINES);
        }
        self.finish(failed);
    }

    /// Whether there is anything to open.
    pub fn has_detail(&self) -> bool {
        !self.detail.is_empty()
    }
}

fn base_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// The row for a tool call: a plain label, never the tool's raw name when a
/// word says it better ("Run", "Read"), the way the window's tool rows read.
fn step_for(id: &str, name: &str, input: &Value) -> Step {
    let s = |key: &str| input[key].as_str().unwrap_or_default();
    match name {
        "file_read" => Step::new(id, "Read", &read_label(&read_files(input))),
        "chapter" => {
            let mut step = Step::new(id, CHAPTER, s("title").trim());
            step.outcome = Outcome::Done;
            step
        }
        "file_write" => {
            let mut step = Step::new(id, "Write", &base_name(s("path")));
            let content = plain(s("content"));
            let lines = content.lines().count();
            step.change = Some((lines, 0));
            step.detail = content.lines().take(DETAIL_LINES).map(|l| format!("+{l}")).collect();
            if lines > DETAIL_LINES {
                step.detail.push(format!(" … {} more lines", lines - DETAIL_LINES));
            }
            step
        }
        "file_edit" => edit_step(id, input),
        "shell_execute" | "shell_spawn" => Step::new(id, "Run", s("command").lines().next().unwrap_or_default()),
        "terminal" => Step::new(id, "Terminal", s("command")),
        "grep" => Step::new(id, "Search", s("pattern")),
        "glob" => Step::new(id, "Find", s("pattern")),
        // What it asked and about what: "outline groups.ts",
        // "usages PianoRoll::Draw", "search login session".
        "code" => {
            let names = input["names"].as_array().map(|names| names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | ")).unwrap_or_default();
            let about = [s("name"), names.as_str(), s("query")].into_iter().find(|text| !text.trim().is_empty()).map(str::to_string);
            let about = about.unwrap_or_else(|| base_name(s("path")));
            Step::new(id, "Code", format!("{} {about}", s("op")).trim())
        }
        "move_path" => Step::new(id, "Move", &base_name(s("source"))),
        "delete_path" => Step::new(id, "Delete", &base_name(s("path"))),
        "folder_create" => Step::new(id, "Folder", s("path")),
        "shell_read_output" => Step::new(id, "Output", ""),
        "shell_kill" => Step::new(id, "Stop", ""),
        "design_guidelines" | "canvas_guidelines" | "transcript_guidelines" | "phone_guidelines" => {
            Step::new(id, "Guide", name.trim_end_matches("_guidelines"))
        }
        "workspace_tree" => {
            let path = s("path").trim();
            Step::new(id, "List", if path.is_empty() || path == "." { "project" } else { path })
        }
        "auroro_websearch" => Step::new(id, "Web", s("query")),
        "tool_search" => Step::new(id, "Tools", s("query")),
        "call_tool" => {
            let inner = s("name");
            step_for(id, inner, &input["arguments"])
        }
        // A tool with no row of its own is named in words, never by its
        // internal name: "generate_image" reads "Tool  generate image", a
        // server's tool "MCP  docs search".
        other => {
            let (kind, rest) = match (other.strip_prefix("mcp_"), other.strip_prefix("browser_")) {
                (Some(rest), _) => ("MCP", rest),
                (_, Some(rest)) => ("Browser", rest),
                _ => ("Tool", other),
            };
            Step::new(id, kind, &rest.replace('_', " "))
        }
    }
}

/// Calls that get no row in the card: the checklist's. Its home is the
/// corner of the screen (as the header is in the app), which changes as
/// they land; a row per item, and an empty one per tick, only repeated it.
fn has_no_row(name: &str, input: &Value) -> bool {
    let name = if name == "call_tool" { input["name"].as_str().unwrap_or_default() } else { name };
    matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList")
}

/// What a read names. `file_read` takes one file or several, and models
/// write that four ways (`tools/file_workspace_search/file_read.rs`):
/// `path` as a string, `path` or `paths` as a list, and a list flattened
/// into a string (`"[\"a.ts\", \"b.ts\"]"`). Seen in Alvan's recording
/// (2026-12-10): only the first was read, so most rows said "Read" and
/// nothing else.
fn read_files(input: &Value) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for key in ["path", "paths"] {
        match &input[key] {
            Value::String(raw) => match serde_json::from_str::<Vec<String>>(raw) {
                Ok(list) => files.extend(list),
                Err(_) => files.push(raw.clone()),
            },
            Value::Array(list) => files.extend(list.iter().filter_map(|entry| entry.as_str().or_else(|| entry["path"].as_str())).map(str::to_string)),
            _ => {}
        }
    }
    files.retain(|file| !file.trim().is_empty());
    files.dedup();
    files
}

/// The files of a read as its row names them: up to two names, then a count.
fn read_label(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [one] => base_name(one),
        [first, second] => format!("{}, {}", base_name(first), base_name(second)),
        [first, second, rest @ ..] => format!("{}, {} and {} more", base_name(first), base_name(second), rest.len()),
    }
}

/// How many lines a read brought back, and how many of its files could not
/// be read. Zeroes when the result is not the tool's JSON.
fn read_counts(content: &str) -> (u64, usize) {
    let Ok(value) = serde_json::from_str::<Value>(content) else { return (0, 0) };
    match value["files"].as_array() {
        // A file's row counts its lines as `lines` in a several-file read
        // and as `totalLines` in a single one.
        Some(files) => (
            files.iter().filter(|file| file["success"] != false).filter_map(|file| file["lines"].as_u64().or_else(|| file["totalLines"].as_u64())).sum(),
            files.iter().filter(|file| file["success"] == false).count(),
        ),
        None => (value["totalLines"].as_u64().unwrap_or(0), 0),
    }
}

/// What a read brought back, in a few words: "77 lines", or for several
/// files "898 lines · 1 failed".
fn read_fact(lines: u64, failed: usize) -> Option<String> {
    let mut fact = if lines > 0 { format!("{lines} line{}", if lines == 1 { "" } else { "s" }) } else { String::new() };
    if failed > 0 {
        fact = format!("{fact}{}{failed} failed", if fact.is_empty() { "" } else { " · " });
    }
    Some(fact).filter(|fact| !fact.is_empty())
}

/// The code a command ended with, when its result says.
fn exit_code(content: &str) -> Option<i64> {
    serde_json::from_str::<Value>(content).ok()?["exitCode"].as_i64()
}

/// The row for `file_edit`. The tool takes one change (`path`, `old_string`,
/// `new_string`) or several at once (`edits`, older `replacements`: each with
/// its own strings and, optionally, its own file). All of them are the step:
/// the file's name (and how many more files), every change's diff in order,
/// and the lines added and removed in total.
fn edit_step(id: &str, input: &Value) -> Step {
    let top_path = input["path"].as_str().unwrap_or_default();
    let batch = ["edits", "replacements"].iter().find_map(|key| input[*key].as_array()).filter(|edits| !edits.is_empty());
    let Some(edits) = batch else {
        let mut step = Step::new(id, "Edit", &base_name(top_path));
        let (lines, change) = diff(input["old_string"].as_str().unwrap_or_default(), input["new_string"].as_str().unwrap_or_default());
        step.detail = lines;
        step.change = Some(change);
        return step;
    };
    let mut files: Vec<&str> = Vec::new();
    let (mut detail, mut added, mut removed) = (Vec::new(), 0, 0);
    for edit in edits {
        let path = edit["path"].as_str().filter(|p| !p.is_empty()).unwrap_or(top_path);
        if !path.is_empty() && !files.contains(&path) {
            files.push(path);
        }
        let (lines, (plus, minus)) = diff(edit["old_string"].as_str().unwrap_or_default(), edit["new_string"].as_str().unwrap_or_default());
        if !detail.is_empty() {
            detail.push(" ⋯".to_string());
        }
        detail.extend(lines);
        added += plus;
        removed += minus;
    }
    detail.truncate(DIFF_LINES);
    let label = match files.as_slice() {
        [] => String::new(),
        [one] => base_name(one),
        [first, rest @ ..] => format!("{} and {} more", base_name(first), rest.len()),
    };
    let mut step = Step::new(id, "Edit", &label);
    step.detail = detail;
    step.change = Some((added, removed));
    step
}

/// A tool's result as something to read. Most tools answer with a JSON
/// envelope; shown raw it is one endless line of quotes and `\n`. A command's
/// envelope becomes what the command printed; any other becomes its main
/// text when it has one, else the JSON laid out over lines.
fn readable(content: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(content) else {
        return content.to_string();
    };
    match &value {
        Value::String(text) => text.clone(),
        Value::Object(fields) => {
            let text = |key: &str| fields.get(key).and_then(Value::as_str).map(str::trim_end).filter(|t| !t.is_empty());
            if fields.contains_key("stdout") || fields.contains_key("stderr") {
                let mut printed: Vec<String> = [text("stdout"), text("stderr")].into_iter().flatten().map(str::to_string).collect();
                if printed.is_empty() {
                    printed.push(match fields.get("exitCode").and_then(Value::as_i64) {
                        Some(code) => format!("(no output, exit {code})"),
                        None => "(no output)".to_string(),
                    });
                }
                return printed.join("\n");
            }
            ["content", "output", "text", "result", "message", "error"]
                .iter()
                .find_map(|key| text(key))
                .map(str::to_string)
                .unwrap_or_else(|| serde_json::to_string_pretty(&value).unwrap_or_else(|_| content.to_string()))
        }
        _ => serde_json::to_string_pretty(&value).unwrap_or_else(|_| content.to_string()),
    }
}

/// Whether a result that was not flagged as an error still says the thing
/// failed: a command that ran and exited with a code other than 0.
fn says_failed(content: &str) -> bool {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(content) else {
        return false;
    };
    fields.get("success").and_then(Value::as_bool) == Some(false) || fields.get("exitCode").and_then(Value::as_i64).is_some_and(|code| code != 0)
}

/// What an edit changed: the lines taken out ('-') and put in ('+') with two
/// lines of what stayed around each change (' '), "⋯" between changes that
/// are apart, and how many lines were added and removed. The whole file's
/// diff is in the app's Review tab.
fn diff(old: &str, new: &str) -> (Vec<String>, (usize, usize)) {
    use similar::ChangeTag;
    let diff = similar::TextDiff::from_lines(old, new);
    let mut lines = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for (n, group) in diff.grouped_ops(2).iter().enumerate() {
        if n > 0 {
            lines.push(" ⋯".to_string());
        }
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let mark = match change.tag() {
                ChangeTag::Delete => {
                    removed += 1;
                    '-'
                }
                ChangeTag::Insert => {
                    added += 1;
                    '+'
                }
                ChangeTag::Equal => ' ',
            };
            lines.push(format!("{mark}{}", plain(change.value().trim_end_matches(['\n', '\r']))));
        }
    }
    let hidden = lines.len().saturating_sub(DIFF_LINES);
    if hidden > 0 {
        lines.truncate(DIFF_LINES);
        lines.push(format!(" … {hidden} more lines"));
    }
    (lines, (added, removed))
}

/// The first `n` lines of a tool's output, made plain for the screen.
fn first_lines(text: &str, n: usize) -> Vec<String> {
    let text = plain(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = lines.iter().take(n).map(|l| format!(" {l}")).collect();
    if lines.len() > n {
        out.push(format!(" … {} more lines", lines.len() - n));
    }
    out
}

fn append_lines(lines: &mut Vec<String>, chunk: &str) {
    // A piece of a stream, so only what cannot span two pieces is cleaned.
    let chunk = chunk.replace('\t', "    ").replace('\r', "");
    let mut parts = chunk.split('\n');
    if let Some(first) = parts.next() {
        match lines.last_mut() {
            Some(last) => last.push_str(first),
            None => lines.push(format!(" {first}")),
        }
    }
    lines.extend(parts.map(|p| format!(" {p}")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn turn() -> Turn {
        Turn::new("t1", "fix the tests", 0)
    }

    #[test]
    fn steps_become_labels_and_the_answer_is_what_comes_after_the_last_step() {
        let mut t = turn();
        t.apply(&json!({"type":"thinking","text":"The tests compare by address."}));
        t.apply(&json!({"type":"text_delta","delta":"Checking the file. "}));
        t.apply(&json!({"type":"tool_use","id":"a","name":"file_read","input":{"path":"E:/x/src/wordmark.rs"}}));
        t.apply(&json!({"type":"tool_execution_result","id":"a","name":"file_read","input":{},"content":"1 line\n2 line","is_error":false}));
        t.apply(&json!({"type":"tool_use","id":"b","name":"file_edit","input":{"path":"E:/x/src/wordmark.rs","old_string":"pub const LARGE","new_string":"pub static LARGE"}}));
        t.apply(&json!({"type":"tool_execution_result","id":"b","name":"file_edit","input":{},"content":"ok","is_error":false}));
        t.apply(&json!({"type":"text_delta","delta":"Both tests pass now."}));
        let kinds: Vec<&str> = t.steps.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(kinds, ["Thought", "Note", "Read", "Edit"]);
        assert_eq!(t.steps[2].label, "wordmark.rs");
        assert_eq!(t.steps[3].change, Some((1, 1)));
        assert_eq!(t.steps[3].detail, ["-pub const LARGE", "+pub static LARGE"]);
        assert_eq!(t.answer, "Both tests pass now.");
        assert!(t.steps.iter().all(|s| s.outcome == Outcome::Done));
    }

    #[test]
    fn a_failed_command_is_marked_and_stopping_ends_what_still_runs() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"r","name":"shell_execute","input":{"command":"cargo test\n--lib"}}));
        assert_eq!(t.steps[0].label, "cargo test", "the first line of the command");
        t.apply(&json!({"type":"tool_execution_result","id":"r","name":"shell_execute","input":{},"content":"error[E0277]","is_error":true}));
        assert_eq!(t.steps[0].outcome, Outcome::Failed);
        t.apply(&json!({"type":"tool_use","id":"s","name":"grep","input":{"pattern":"LARGE"}}));
        t.end(TurnState::Stopped);
        assert_eq!(t.steps[1].outcome, Outcome::Failed);
        assert_eq!(t.state, TurnState::Stopped);
        assert!(t.steps.iter().all(|s| s.outcome != Outcome::Running));
    }

    /// Seen in Alvan's build (2026-12-10): an edit that changes several
    /// places at once read "Edit  +0 −0" with no file name, because only the
    /// one-change form of the tool's arguments was read.
    #[test]
    fn an_edit_of_several_places_names_its_file_and_counts_every_change() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"e","name":"file_edit","input":{"path":"E:/x/snake.py","edits":[
            {"old_string":"W = 40","new_string":"W = 50"},
            {"old_string":"H = 18\nGAP = 1","new_string":"H = 20"}
        ]}}));
        let step = &t.steps[0];
        assert_eq!((step.label.as_str(), step.change), ("snake.py", Some((2, 3))));
        assert_eq!(step.detail, ["-W = 40", "+W = 50", " ⋯", "-H = 18", "-GAP = 1", "+H = 20"]);
        // Each change may name its own file.
        t.apply(&json!({"type":"tool_use","id":"f","name":"file_edit","input":{"edits":[
            {"path":"a.py","old_string":"x","new_string":"y"},
            {"path":"b.py","old_string":"x","new_string":"y"}
        ]}}));
        assert_eq!(t.steps[1].label, "a.py and 1 more");
    }

    /// Alvan's recording, 2026-12-10: most rows said "Read" and nothing else.
    /// The tool takes its files four ways and only one was read.
    #[test]
    fn a_read_names_its_files_however_the_model_wrote_them() {
        let label = |input: Value| step_for("r", "file_read", &input).label;
        assert_eq!(label(json!({"path": "src/server/mail/send.ts"})), "send.ts");
        assert_eq!(label(json!({"path": ["a/one.ts", "b/two.ts"]})), "one.ts, two.ts");
        assert_eq!(label(json!({"paths": ["one.ts", "two.ts", "three.ts", "four.ts"]})), "one.ts, two.ts and 2 more");
        assert_eq!(label(json!({"path": "[\"one.ts\", \"two.ts\"]"})), "one.ts, two.ts", "a list flattened into a string");
        assert_eq!(label(json!({"paths": [{"path": "one.ts"}]})), "one.ts");

        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"r","name":"file_read","input":{"path":"a.ts"}}));
        t.apply(&json!({"type":"tool_execution_result","id":"r","name":"file_read","input":{},"is_error":false,
            "content": json!({"success":true,"path":"a.ts","content":"x\ny","totalLines":77}).to_string()}));
        assert_eq!(t.steps[0].fact.as_deref(), Some("77 lines"));
        let several = json!({"files":[{"path":"a","success":true,"lines":800},{"path":"b","success":true,"lines":98},{"path":"c","success":false}]}).to_string();
        assert_eq!(read_counts(&several), (898, 1));
        assert_eq!(read_fact(898, 1).as_deref(), Some("898 lines · 1 failed"));
        assert_eq!((read_counts("not json"), read_fact(0, 0)), ((0, 0), None));
    }

    /// The same recording: a read asked for together with a long command
    /// showed a spinner and "1m 49s" of its own while it had not started.
    #[test]
    fn a_step_behind_a_running_one_waits_and_its_clock_starts_when_it_does() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"run","name":"shell_execute","input":{"command":"pnpm test"}}));
        t.apply(&json!({"type":"tool_use","id":"read","name":"file_read","input":{"path":"a.ts"}}));
        t.apply(&json!({"type":"tool_execution_start","id":"run","name":"shell_execute","input":{}}));
        assert!(!t.waits(0) && t.waits(1), "the command runs; the read is behind it");
        assert_eq!(t.running_command(), Some("run"));
        t.apply(&json!({"type":"tool_execution_result","id":"run","name":"shell_execute","input":{},"content":"ok","is_error":false}));
        assert!(!t.waits(1), "nothing is in front of it any more");
        let asked = t.steps[1].started;
        std::thread::sleep(Duration::from_millis(5));
        t.apply(&json!({"type":"tool_execution_start","id":"read","name":"file_read","input":{}}));
        assert!(t.steps[1].begun && t.steps[1].started > asked, "its clock counts from its own start");
        assert_eq!(t.running_command(), None);
    }

    /// Alvan, 2026-12-10: with Chapters on in his settings the model calls
    /// `chapter`, and the terminal showed it as one more step. It is a
    /// heading: no outcome, nothing to open, not counted as work, and it
    /// knows how long its part took once the next one starts.
    #[test]
    fn a_chapter_is_a_heading_over_the_rows_that_follow() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"c1","name":"chapter","input":{"title":"  Map the project  "}}));
        t.apply(&json!({"type":"tool_execution_result","id":"c1","name":"chapter","input":{},"content":"{\"success\":true,\"chapter\":\"Map the project\"}","is_error":false}));
        t.apply(&json!({"type":"tool_use","id":"r","name":"file_read","input":{"path":"a.ts"}}));
        let chapter = &t.steps[0];
        assert_eq!((chapter.kind.as_str(), chapter.label.as_str(), chapter.outcome.clone()), (CHAPTER, "Map the project", Outcome::Done));
        assert!(!chapter.has_detail() && !chapter.is_work() && chapter.took.is_none(), "still the open chapter");
        t.apply(&json!({"type":"tool_use","id":"c2","name":"chapter","input":{"title":"Run the checks"}}));
        assert!(t.steps[0].took.is_some(), "the first chapter ended when the second began");
        t.end(TurnState::Done);
        assert!(t.steps[2].took.is_some() && t.steps[2].outcome == Outcome::Done, "the last one ends with the turn, and never reads as failed");
    }

    /// Seen in the same build: an opened Run showed the tool's JSON envelope
    /// on one line instead of what the command printed.
    #[test]
    fn a_commands_result_reads_as_what_it_printed_and_a_bad_exit_is_a_failure() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"r","name":"shell_execute","input":{"command":"python snake.py --selftest"}}));
        let result = json!({"success":true,"type":"inline","command":"python snake.py --selftest","stdout":"28 checks\nall ok\n","stderr":"","exitCode":0}).to_string();
        t.apply(&json!({"type":"tool_execution_result","id":"r","name":"shell_execute","input":{},"content":result,"is_error":false}));
        assert_eq!(t.steps[0].detail, [" 28 checks", " all ok"]);
        assert_eq!(t.steps[0].outcome, Outcome::Done);

        t.apply(&json!({"type":"tool_use","id":"s","name":"shell_execute","input":{"command":"cargo test"}}));
        let result = json!({"success":false,"type":"inline","stdout":"","stderr":"error[E0277]: mismatched","exitCode":101}).to_string();
        t.apply(&json!({"type":"tool_execution_result","id":"s","name":"shell_execute","input":{},"content":result,"is_error":false}));
        assert_eq!(t.steps[1].detail, [" error[E0277]: mismatched"]);
        assert_eq!(t.steps[1].outcome, Outcome::Failed, "exit 101 is a failure even when the tool call itself worked");
        assert_eq!(t.steps[1].fact.as_deref(), Some("exit 101"), "and its row says how it ended");

        assert_eq!(readable(r#"{"stdout":"","stderr":"","exitCode":0}"#), "(no output, exit 0)");
        assert_eq!(readable(r#"{"matches":3,"files":["a.rs"]}"#).lines().count(), 6, "any other envelope is laid out over lines");
        assert_eq!(readable("plain text"), "plain text");
    }

    #[test]
    fn a_message_sent_mid_turn_is_a_row_of_its_own_and_the_answer_starts_after_it() {
        let mut t = turn();
        t.apply(&json!({"type":"text_delta","delta":"Looking."}));
        t.apply(&json!({"type":"queued_message_injected","text":"also check the tests","origin":"user"}));
        t.apply(&json!({"type":"queued_message_injected","text":"Finished pnpm test · exit 0","origin":"process"}));
        t.apply(&json!({"type":"text_delta","delta":"Done."}));
        let rows: Vec<(&str, &str)> = t.steps.iter().map(|s| (s.kind.as_str(), s.label.as_str())).collect();
        assert_eq!(rows, [(NOTE, "Looking."), (YOU, "also check the tests"), (NOTE, "Finished pnpm test · exit 0")]);
        assert_eq!(t.answer, "Done.");
    }

    #[test]
    fn how_full_the_chat_is_follows_the_newest_request() {
        let mut t = turn();
        assert_eq!(t.context_tokens, None);
        t.apply(&json!({"type":"stream_attempt_started"}));
        t.apply(&json!({"type":"usage","input_tokens":1_000,"output_tokens":0,"cache_read_input_tokens":40_000}));
        t.apply(&json!({"type":"usage","input_tokens":0,"output_tokens":500}));
        assert_eq!(t.context_tokens, Some(41_000), "a part report never lowers the request's reading");
        t.apply(&json!({"type":"stream_attempt_started"}));
        t.apply(&json!({"type":"usage","input_tokens":2_000,"output_tokens":100,"cache_read_input_tokens":10_000}));
        assert_eq!(t.context_tokens, Some(12_100), "the next request is read on its own");
        t.apply(&json!({"type":"context_reading","used_tokens":90_000,"estimated":true}));
        assert_eq!(t.context_tokens, Some(90_000));
    }

    fn saved(role: &str, content: &str, at: &str) -> crate::db::Message {
        crate::db::Message {
            id: format!("{role}-{at}"),
            role: role.into(),
            content: content.into(),
            timestamp: at.into(),
            tool_calls: None,
            thinking: None,
            is_thinking: None,
            tools: None,
            timeline: None,
            tool_proposal: None,
            attached_selected_elements: None,
            attached_prompt_chips: None,
            usage: None,
            request_ms: None,
        }
    }

    #[test]
    fn a_saved_chat_reads_back_as_the_same_rows_a_live_turn_draws() {
        let mut first = saved("assistant", "", "2026-12-10T10:00:20Z");
        first.tool_calls = Some(vec![
            crate::db::ToolCall { id: "a".into(), name: "file_read".into(), arguments: r#"{"path":"E:/x/src/a.rs"}"#.into(), result: Some("1 line".into()) },
            crate::db::ToolCall { id: "b".into(), name: "shell_execute".into(), arguments: r#"{"command":"cargo test"}"#.into(), result: Some("[error] exit 101".into()) },
        ]);
        first.timeline = Some(json!([
            {"kind":"thinking","id":"t","text":"Compare by address.","durationMs":9000},
            {"kind":"content","id":"c","text":"Checking the file."},
            {"kind":"tool","id":"a"},
            {"kind":"user_injection","id":"i","text":"and run the tests"},
            {"kind":"tool","id":"b"},
        ]));
        let mut second = saved("assistant", "Both fail for the same reason.", "2026-12-10T10:01:52Z");
        second.timeline = Some(json!([{"kind":"content","id":"c2","text":"Both fail for the same reason."}]));
        second.usage = Some(crate::agent_runtime::types::TokenUsage {
            input_tokens: 2_000,
            output_tokens: 300,
            cache_creation_input_tokens: None,
            cache_read_input_tokens: Some(60_000),
            estimated: None,
            cost_usd: None,
        });
        let messages = [
            saved("user", "fix the tests", "2026-12-10T10:00:00Z"),
            first,
            second,
            saved("user", "thanks", "2026-12-10T10:05:00Z"),
        ];
        let turns = from_saved(&messages);
        assert_eq!(turns.len(), 2);
        let t = &turns[0];
        assert_eq!((t.user.as_str(), &t.state, t.folded), ("fix the tests", &TurnState::Done, true));
        let rows: Vec<(&str, &str, Outcome)> = t.steps.iter().map(|s| (s.kind.as_str(), s.label.as_str(), s.outcome)).collect();
        assert_eq!(
            rows,
            [
                ("Thought", "", Outcome::Done),
                (NOTE, "Checking the file.", Outcome::Done),
                ("Read", "a.rs", Outcome::Done),
                (YOU, "and run the tests", Outcome::Done),
                ("Run", "cargo test", Outcome::Failed),
            ]
        );
        assert_eq!(t.steps[0].took, Some(Duration::from_secs(9)), "a thought's time was saved");
        assert_eq!(t.steps[2].took, None, "a tool's was not, so no clock is drawn");
        assert_eq!(t.answer, "Both fail for the same reason.");
        assert_eq!(t.elapsed(), Some(Duration::from_secs(112)));
        assert_eq!(t.context_tokens, Some(62_300));
        assert_eq!((turns[1].user.as_str(), turns[1].elapsed()), ("thanks", None));
    }

    #[test]
    fn a_tool_reached_through_call_tool_reads_as_itself() {
        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"c","name":"call_tool","input":{"name":"grep","arguments":{"pattern":"static"}}}));
        assert_eq!((t.steps[0].kind.as_str(), t.steps[0].label.as_str()), ("Search", "static"));
        t.apply(&json!({"type":"tool_use","id":"d","name":"call_tool","input":{"name":"mcp_docs_search","arguments":{}}}));
        assert_eq!((t.steps[1].kind.as_str(), t.steps[1].label.as_str()), ("MCP", "docs search"));
    }

    /// Alvan's second recording, 2026-12-10: rows that said "Code outline",
    /// "design_guidelines", "ChecklistAdd playback counts…" and a bare
    /// "Checklist" for every tick.
    #[test]
    fn every_row_says_what_it_did_in_words_and_the_checklist_has_none() {
        let row = |name: &str, input: Value| {
            let step = step_for("x", name, &input);
            format!("{} {}", step.kind, step.label).trim().to_string()
        };
        assert_eq!(row("code", json!({"op":"outline","path":"src/server/groups.ts"})), "Code outline groups.ts");
        assert_eq!(row("code", json!({"op":"usages","name":"PianoRoll::Draw"})), "Code usages PianoRoll::Draw");
        assert_eq!(row("code", json!({"op":"search","query":"login session"})), "Code search login session");
        assert_eq!(row("design_guidelines", json!({"platform":"web"})), "Guide design");
        assert_eq!(row("generate_image", json!({})), "Tool generate image");
        assert_eq!(row("browser_navigate", json!({})), "Browser navigate");

        let mut t = turn();
        t.apply(&json!({"type":"tool_use","id":"a","name":"TaskCreate","input":{"subject":"Add playback counts"}}));
        t.apply(&json!({"type":"tool_use","id":"b","name":"TaskUpdate","input":{"taskId":"1","status":"completed"}}));
        t.apply(&json!({"type":"tool_execution_result","id":"a","name":"TaskCreate","input":{},"content":"ok","is_error":false}));
        assert!(t.steps.is_empty(), "the checklist lives in the corner, not in the card");
    }
}
