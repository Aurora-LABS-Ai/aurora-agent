//! "How far along is it?" in one small answer.
//!
//! Following a long run through `watch` costs the caller a line per tool
//! call. Most of the time it wants five facts: is it still running, is it
//! waiting for me, what step is it on, what did it last say, and how long has
//! it been going. Every one of them is already in the transcript: Aurora's
//! checklist (`TaskCreate` / `TaskUpdate` results carry the whole list), its
//! chapter titles, the open `ask_question` call. [`read`] gathers them.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use super::super::inbox::Inbox;
use super::super::task::{DeliveryOutcome, ResultKind, TaskEvent, TaskRequest};
use super::changes::{self, FileChange};
use super::deliverables::{self, CanvasDoc};
use super::question::{self, PendingQuestion};
use super::transcript;

/// Where a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Written, not picked up by an Aurora yet.
    Queued,
    /// Picked up; its turn has not begun.
    Starting,
    /// Waiting for its conversation's running turn to end.
    WaitingForTurn,
    Running,
    /// Paused on `ask_question`.
    WaitingForAnswer,
    /// Handed to a running turn; see `joined_task`.
    DeliveredIntoTurn,
    /// The turn ended with its checklist still open: Aurora stopped part-way
    /// and is waiting for someone to say go on. Not `done`, which a caller
    /// reads as "finished, review it" (field report re-test, gap 3).
    WaitingForUser,
    Done,
    Failed,
    Stopped,
}

impl TaskState {
    /// The run will not change any more.
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Failed | Self::Stopped | Self::DeliveredIntoTurn | Self::WaitingForUser
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::WaitingForTurn => "waiting_for_turn",
            Self::Running => "running",
            Self::WaitingForAnswer => "waiting_for_answer",
            Self::DeliveredIntoTurn => "delivered_into_turn",
            Self::WaitingForUser => "waiting_for_user",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// One checklist item, as Aurora's `TaskCreate` / `TaskUpdate` report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoItem {
    pub title: String,
    /// `pending`, `in_progress`, `completed` or `cancelled`.
    pub status: String,
}

/// Everything [`read`] found.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgress {
    pub task_id: String,
    pub state: TaskState,
    pub thread_id: Option<String>,
    pub workspace_path: Option<String>,
    pub model: Option<String>,
    /// When the request was written, RFC3339.
    pub created_at: Option<String>,
    pub elapsed_ms: Option<u64>,
    pub chapter: Option<String>,
    pub todo: Vec<TodoItem>,
    pub tool_calls: u32,
    pub failed_tools: u32,
    /// The last thing Aurora said, whole.
    pub last_message: Option<String>,
    pub question: Option<PendingQuestion>,
    pub changes: Vec<FileChange>,
    /// For `delivered_into_turn`: the task it joined, when known.
    pub joined_task: Option<String>,
    /// For a follow-up task: the task whose conversation the person continued.
    pub follows: Option<String>,
    /// Turns the person started in this task's conversation afterwards, as
    /// follow-up tasks, oldest first. The last one is where the work is now.
    pub followed_by: Vec<String>,
    /// The state of the newest of [`Self::followed_by`].
    pub followup_state: Option<TaskState>,
    /// The checklist was carried over from the task this one follows, because
    /// this turn has not touched it yet.
    pub todo_carried: bool,
    /// The final answer, once done. Whole, also in `--json`.
    pub result: Option<String>,
    /// Characters in [`Self::result`].
    pub result_chars: Option<usize>,
    /// The file holding the whole final answer, written when the task ended.
    pub answer_file: Option<String>,
    /// Canvas documents the task presented, with their files once it ended.
    pub canvas: Vec<CanvasDoc>,
    /// The conversation's own record on disk (`conversation.jsonl`).
    pub conversation_file: Option<String>,
    /// Why an answer or Canvas file could not be written or read.
    pub deliverables_error: Option<String>,
    pub error: Option<String>,
}

/// The request behind a task, wherever it is in its life.
pub fn request_of(inbox: &Inbox, task_id: &str) -> Option<TaskRequest> {
    inbox
        .read_request(&inbox.claimed_path(task_id))
        .or_else(|_| inbox.read_request(&inbox.task_path(task_id)))
        .ok()
}

/// [`request_of`] in the real task directory, for the turn that runs a task.
pub fn request_of_open_inbox(task_id: &str) -> Option<TaskRequest> {
    request_of(&Inbox::open(), task_id)
}

/// The checklist in a `TaskCreate` / `TaskUpdate` / `TaskList` result.
fn todo_from(content: &str) -> Option<Vec<TodoItem>> {
    let value: Value = serde_json::from_str(content).ok()?;
    let items = value.get("items")?.as_array()?;
    Some(
        items
            .iter()
            .filter_map(|item| {
                Some(TodoItem {
                    title: item.get("content").or_else(|| item.get("subject"))?.as_str()?.to_string(),
                    status: item.get("status")?.as_str()?.to_string(),
                })
            })
            .collect(),
    )
}

/// The checklist as the last checklist result in `events` left it.
fn last_todo(events: &[TaskEvent]) -> Vec<TodoItem> {
    let mut names = std::collections::HashMap::new();
    let mut todo = Vec::new();
    for event in events {
        match event {
            TaskEvent::Tool { tool_use_id, name, .. } => {
                names.insert(tool_use_id.as_str(), name.as_str());
            }
            TaskEvent::ToolResult { tool_use_id, name, content, .. } => {
                let name = names.get(tool_use_id.as_str()).copied().unwrap_or(name.as_str());
                if matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList") {
                    if let Some(list) = todo_from(content) {
                        todo = list;
                    }
                }
            }
            _ => {}
        }
    }
    todo
}

/// An RFC3339 instant in this machine's local time, with its offset:
/// "2026-11-08 05:19:52 +06:00". The input unchanged when it does not parse.
pub fn local_time(at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(at)
        .map(|instant| {
            instant
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|_| at.to_string())
}

/// The last block of assistant text: deltas joined until the next other event.
fn last_message(events: &[TaskEvent]) -> Option<String> {
    let mut last = None;
    let mut current = String::new();
    for event in events {
        match event {
            TaskEvent::Text { text } => current.push_str(text),
            TaskEvent::Thinking { .. } | TaskEvent::Usage { .. } => {}
            _ => {
                if !current.trim().is_empty() {
                    last = Some(current.trim().to_string());
                }
                current.clear();
            }
        }
    }
    if !current.trim().is_empty() {
        last = Some(current.trim().to_string());
    }
    last
}

/// Read a task's progress. `None` when no such task exists here.
pub fn read(inbox: &Inbox, task_id: &str) -> Option<TaskProgress> {
    let request = request_of(inbox, task_id);
    let transcript_exists = inbox.transcript_path(task_id).exists();
    if request.is_none() && !transcript_exists {
        return None;
    }
    let events = transcript::read_all(inbox, task_id);

    let mut progress = TaskProgress {
        task_id: task_id.to_string(),
        state: TaskState::Starting,
        thread_id: request.as_ref().and_then(|r| r.thread_id.clone()),
        workspace_path: request.as_ref().map(|r| r.workspace_path.clone()),
        model: request.as_ref().and_then(TaskRequest::model_pin),
        created_at: request.as_ref().map(|r| r.created_at.clone()),
        elapsed_ms: None,
        chapter: None,
        todo: Vec::new(),
        tool_calls: 0,
        failed_tools: 0,
        last_message: last_message(&events),
        question: question::pending(&events),
        changes: changes::collect(&events),
        joined_task: None,
        follows: request.as_ref().and_then(|r| r.follows.clone()),
        followed_by: super::followup::followed_by(inbox, task_id),
        followup_state: None,
        todo_carried: false,
        result: None,
        result_chars: None,
        answer_file: None,
        canvas: Vec::new(),
        conversation_file: None,
        deliverables_error: None,
        error: None,
    };

    let mut tool_names = std::collections::HashMap::new();
    let mut started = false;
    let mut delivered = None;
    let mut waiting_for_turn = false;
    for event in &events {
        match event {
            TaskEvent::Dispatch { thread_id, workspace_path, model, .. } => {
                started = true;
                waiting_for_turn = false;
                // A hand-over the running turn never read becomes a turn of
                // its own; from here on it is an ordinary run.
                delivered = None;
                progress.joined_task = None;
                progress.thread_id = Some(thread_id.clone());
                progress.workspace_path = Some(workspace_path.clone());
                if model.is_some() {
                    progress.model = model.clone();
                }
            }
            TaskEvent::Delivery { outcome, thread_id, joined_task, .. } => {
                if thread_id.is_some() {
                    progress.thread_id = thread_id.clone();
                }
                match outcome {
                    DeliveryOutcome::Queued => waiting_for_turn = true,
                    DeliveryOutcome::IntoTurn => {
                        delivered = Some(());
                        progress.joined_task = joined_task.clone();
                    }
                }
            }
            TaskEvent::Tool { tool_use_id, name, input } => {
                progress.tool_calls += 1;
                tool_names.insert(tool_use_id.clone(), name.clone());
                if name == "chapter" {
                    if let Some(title) = input.get("title").and_then(Value::as_str) {
                        progress.chapter = Some(title.trim().to_string());
                    }
                }
            }
            TaskEvent::ToolResult { name, ok, content, .. } => {
                if !ok {
                    progress.failed_tools += 1;
                }
                if matches!(name.as_str(), "TaskCreate" | "TaskUpdate" | "TaskList") {
                    if let Some(todo) = todo_from(content) {
                        progress.todo = todo;
                    }
                }
            }
            TaskEvent::Result { subtype, result, error, duration_ms, .. } => {
                progress.state = match (subtype, delivered) {
                    (ResultKind::Success, Some(())) => TaskState::DeliveredIntoTurn,
                    (ResultKind::Success, None) => TaskState::Done,
                    (ResultKind::Error, _) => TaskState::Failed,
                    (ResultKind::Cancelled, _) => TaskState::Stopped,
                };
                progress.result = result.clone();
                progress.error = error.clone();
                if *duration_ms > 0 {
                    progress.elapsed_ms = Some(*duration_ms);
                }
            }
            _ => {}
        }
    }

    // Where the work is now, when the person carried on in the window. Each
    // follow-up is newer than the task it follows, so this chain ends.
    if let Some(newest) = progress.followed_by.last() {
        progress.followup_state = read(inbox, newest).map(|found| found.state);
    }

    // A follow-up continues the work of the task before it, usually on the
    // same checklist; until its own turn touches the list, show that one.
    if progress.todo.is_empty() {
        if let Some(parent) = &progress.follows {
            let carried = last_todo(&transcript::read_all(inbox, parent));
            if !carried.is_empty() {
                progress.todo = carried;
                progress.todo_carried = true;
            }
        }
    }

    // Ended cleanly with work left on its own checklist: paused, not done.
    if progress.state == TaskState::Done
        && progress
            .todo
            .iter()
            .any(|item| item.status == "pending" || item.status == "in_progress")
    {
        progress.state = TaskState::WaitingForUser;
    }

    if !progress.state.is_final() {
        progress.state = if inbox.task_path(task_id).exists() {
            TaskState::Queued
        } else if waiting_for_turn && !started {
            TaskState::WaitingForTurn
        } else if progress.question.is_some() {
            TaskState::WaitingForAnswer
        } else if started || delivered.is_some() {
            // Handed to a running turn and not read yet: it is part of a
            // running turn.
            TaskState::Running
        } else {
            TaskState::Starting
        };
    }

    if progress.elapsed_ms.is_none() {
        progress.elapsed_ms = progress
            .created_at
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_milliseconds().max(0) as u64);
    }

    progress.result = deliverables::whole_result(&events, progress.result.take());
    progress.result_chars = progress.result.as_ref().map(|text| text.chars().count());
    attach_deliverables(inbox, &events, &mut progress);
    Some(progress)
}

/// The conversation's file, the Canvas documents the task presented, and,
/// once it ended, the answer and those documents written out as files.
fn attach_deliverables(inbox: &Inbox, events: &[TaskEvent], progress: &mut TaskProgress) {
    let finished = progress.state.is_final();
    let dir = inbox.deliverables_dir(&progress.task_id);
    let mut problems = Vec::new();

    if finished {
        if let Some(answer) = &progress.result {
            match deliverables::write_answer(&dir, answer) {
                Ok(path) => progress.answer_file = Some(path.display().to_string()),
                Err(error) => problems.push(format!("the answer could not be written to {}: {error}", dir.display())),
            }
        }
    }

    let Some(thread) = progress.thread_id.clone() else {
        progress.deliverables_error = (!problems.is_empty()).then(|| problems.join("; "));
        return;
    };
    if let Some(store) = deliverables::conversation_store(&thread) {
        let record = store.session_path(&thread);
        if record.exists() {
            progress.conversation_file = Some(record.display().to_string());
        }
        let ids = deliverables::presented(events);
        match deliverables::canvas_docs(&store, &thread, &ids) {
            Ok(docs) => {
                for (mut doc, content) in docs {
                    if finished {
                        match deliverables::write_canvas(&dir, &doc, &content) {
                            Ok(path) => doc.file = Some(path.display().to_string()),
                            Err(error) => problems.push(format!(
                                "Canvas document {} could not be written to {}: {error}",
                                doc.id,
                                dir.display()
                            )),
                        }
                    }
                    progress.canvas.push(doc);
                }
            }
            Err(error) => problems.push(format!("its Canvas documents could not be read: {error}")),
        }
    }
    progress.deliverables_error = (!problems.is_empty()).then(|| problems.join("; "));
}

/// Block until the task ends, starts waiting for an answer, or `timeout`
/// passes. Returns the progress at that moment.
pub fn wait(inbox: &Inbox, task_id: &str, timeout: Duration) -> Option<TaskProgress> {
    let deadline = Instant::now() + timeout;
    loop {
        let progress = read(inbox, task_id)?;
        if progress.state.is_final()
            || progress.state == TaskState::WaitingForAnswer
            || Instant::now() >= deadline
        {
            return Some(progress);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// A duration a person reads without converting it.
pub fn human_duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60),
    }
}

/// The question, whole, with what to call to answer it.
pub fn render_question(question: &PendingQuestion, answer_hint: &str) -> String {
    let mut lines = vec![match &question.title {
        Some(title) => format!("Aurora is asking: {title}"),
        None => "Aurora is asking:".to_string(),
    }];
    for item in &question.questions {
        lines.push(format!(
            "\n  question {} ({}): {}",
            item.id,
            if item.allow_multiple { "one or more choices" } else { "one choice" },
            item.prompt
        ));
        for option in &item.options {
            lines.push(format!("    - {}: {}", option.id, option.label));
        }
        lines.push("    - or an answer of your own, as text".to_string());
    }
    lines.push(format!("\n{answer_hint}"));
    lines.join("\n")
}

/// Render a progress report as text.
pub fn render(progress: &TaskProgress, answer_hint: &str) -> String {
    let mut lines = vec![format!("task: {}", progress.task_id), format!("state: {}", progress.state.as_str())];
    if progress.state == TaskState::WaitingForUser {
        let done = progress.todo.iter().filter(|t| t.status == "completed").count();
        lines.push(format!(
            "  The turn ended with its checklist open ({done} of {} done): Aurora stopped part-way \
             and is likely waiting to be told to go on. Read its last message below.",
            progress.todo.len()
        ));
    }
    if let Some(at) = &progress.created_at {
        lines.push(format!("sent: {}", local_time(at)));
    }
    if let Some(parent) = &progress.follows {
        lines.push(format!(
            "follows: task {parent}. The user typed this in the Agent Window, in that task's conversation."
        ));
    }
    if let Some(newest) = progress.followed_by.last() {
        let now = progress.followup_state.map(TaskState::as_str).unwrap_or("unknown");
        lines.push(format!(
            "followed by: {} (the user continued this conversation in the window). The newest, \
             task {newest}, is {now}; follow that one for what happens next.",
            progress.followed_by.join(", ")
        ));
    }
    if let Some(ms) = progress.elapsed_ms {
        lines.push(format!(
            "{}: {}",
            if progress.state.is_final() { "took" } else { "running for" },
            human_duration(ms)
        ));
    }
    if let Some(thread) = &progress.thread_id {
        lines.push(format!("conversation: {thread}"));
    }
    if let Some(record) = &progress.conversation_file {
        lines.push(format!("conversation record: {record}"));
    }
    if let Some(model) = &progress.model {
        lines.push(format!("model: {model}"));
    }
    if let Some(joined) = &progress.joined_task {
        lines.push(format!("joined the running turn of task {joined}; follow that task"));
    }
    if let Some(chapter) = &progress.chapter {
        lines.push(format!("chapter: {chapter}"));
    }
    if !progress.todo.is_empty() {
        let done = progress.todo.iter().filter(|t| t.status == "completed").count();
        lines.push(format!(
            "checklist: {done} of {} done{}",
            progress.todo.len(),
            if progress.todo_carried { " (from the task this follows; this turn has not updated it yet)" } else { "" }
        ));
        for item in &progress.todo {
            let mark = match item.status.as_str() {
                "completed" => "[x]",
                "in_progress" => "[>]",
                "cancelled" => "[-]",
                _ => "[ ]",
            };
            lines.push(format!("  {mark} {}", item.title));
        }
    }
    lines.push(format!(
        "tool calls: {}{}",
        progress.tool_calls,
        if progress.failed_tools > 0 { format!(" ({} failed)", progress.failed_tools) } else { String::new() }
    ));
    if !progress.changes.is_empty() {
        lines.push(format!("files changed: {}", progress.changes.len()));
    }
    if let Some(question) = &progress.question {
        lines.push(String::new());
        lines.push(render_question(question, answer_hint));
    }
    if let Some(error) = &progress.error {
        lines.push(format!("\nerror: {error}"));
    }
    if let Some(problem) = &progress.deliverables_error {
        lines.push(format!("\nwarning: {problem}"));
    }
    if let Some(file) = &progress.answer_file {
        lines.push(format!(
            "\nWhole final answer ({} characters): {file}",
            progress.result_chars.unwrap_or_default()
        ));
    }
    if !progress.canvas.is_empty() {
        lines.push(
            "\nCanvas documents it presented (its answer may point to them; they are not part of the answer):"
                .to_string(),
        );
        for doc in &progress.canvas {
            let where_ = match &doc.file {
                Some(file) => format!(": {file}"),
                None => ", written to a file when the task ends".to_string(),
            };
            lines.push(format!(
                "  - {} \"{}\" ({} {}, {} characters){where_}",
                doc.id, doc.title, doc.kind, doc.version, doc.chars
            ));
        }
    }
    match (&progress.result, &progress.last_message) {
        (Some(result), _) if !result.trim().is_empty() => {
            lines.push(format!(
                "\n{}",
                deliverables::present_answer(
                    "What it said at the end",
                    result.trim(),
                    progress.answer_file.as_deref()
                )
            ));
        }
        (_, Some(message)) => lines.push(format!(
            "\n{}",
            deliverables::present_answer("Last message", message, progress.conversation_file.as_deref())
        )),
        _ => {}
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_delegate::task::{
        new_task_id, Delivery, TaskMode, TaskOrigin, TaskSender, TASK_FORMAT_VERSION,
    };
    use serde_json::json;

    fn write(inbox: &Inbox) -> String {
        let id = new_task_id();
        inbox
            .write_request(&TaskRequest {
                version: TASK_FORMAT_VERSION,
                id: id.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                prompt: "do it".into(),
                workspace_path: "E:\\p".into(),
                thread_id: None,
                provider_id: None,
                model: None,
                mode: TaskMode::Agent,
                out_path: None,
                origin: TaskOrigin { pid: 1, cwd: None, host: None },
                sender: TaskSender::default(),
                delivery: Delivery::AfterTurn,
                follows: None,
            })
            .unwrap();
        id
    }

    fn append(inbox: &Inbox, id: &str, events: &[TaskEvent]) {
        let mut transcript = inbox.transcript(id).unwrap();
        for event in events {
            transcript.append(event).unwrap();
        }
    }

    #[test]
    fn an_unclaimed_task_is_queued_and_an_unknown_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        assert_eq!(read(&inbox, &id).unwrap().state, TaskState::Queued);
        assert!(read(&inbox, "nope").is_none());
    }

    #[test]
    fn a_running_task_reports_its_checklist_chapter_and_last_words() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        append(&inbox, &id, &[
            TaskEvent::Dispatch { task_id: id.clone(), thread_id: "th".into(), workspace_path: "E:\\p".into(), model: Some("glm:x".into()), at: "now".into() },
            TaskEvent::Tool { tool_use_id: "c".into(), name: "chapter".into(), input: json!({ "title": "Implement the router" }) },
            TaskEvent::Tool { tool_use_id: "t".into(), name: "TaskCreate".into(), input: json!({}) },
            TaskEvent::ToolResult { tool_use_id: "t".into(), name: "TaskCreate".into(), ok: true, truncated_from: None,
                content: json!({ "items": [
                    { "id": "1", "content": "Verify the catalog", "status": "completed" },
                    { "id": "2", "content": "Implement the router", "status": "in_progress" }
                ]}).to_string() },
            TaskEvent::Text { text: "Router is half ".into() },
            TaskEvent::Text { text: "done.".into() },
        ]);
        let progress = read(&inbox, &id).unwrap();
        assert_eq!(progress.state, TaskState::Running);
        assert_eq!(progress.chapter.as_deref(), Some("Implement the router"));
        assert_eq!(progress.todo.len(), 2);
        assert_eq!(progress.last_message.as_deref(), Some("Router is half done."));
        let text = render(&progress, "");
        assert!(text.contains("checklist: 1 of 2 done"));
        assert!(text.contains("[>] Implement the router"));
    }

    #[test]
    fn an_open_question_is_its_own_state() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        append(&inbox, &id, &[
            TaskEvent::Dispatch { task_id: id.clone(), thread_id: "th".into(), workspace_path: "E:\\p".into(), model: None, at: "now".into() },
            TaskEvent::Tool { tool_use_id: "q".into(), name: "ask_question".into(), input: json!({
                "questions": [{ "id": "a", "prompt": "Which?", "options": [{ "id": "x", "label": "X" }] }]
            }) },
        ]);
        let progress = read(&inbox, &id).unwrap();
        assert_eq!(progress.state, TaskState::WaitingForAnswer);
        assert!(render(&progress, "Answer it.").contains("- x: X"));
    }

    #[test]
    fn a_task_given_to_a_running_turn_ends_as_delivered() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        append(&inbox, &id, &[
            TaskEvent::Delivery { outcome: DeliveryOutcome::IntoTurn, thread_id: Some("th".into()), joined_task: Some("other".into()), reason: None },
            TaskEvent::Result { subtype: ResultKind::Success, result: None, error: None, duration_ms: 0, num_turns: 0 },
        ]);
        let progress = read(&inbox, &id).unwrap();
        assert_eq!(progress.state, TaskState::DeliveredIntoTurn);
        assert_eq!(progress.joined_task.as_deref(), Some("other"));
    }

    #[test]
    fn a_queued_follow_up_waits_for_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        append(&inbox, &id, &[TaskEvent::Delivery { outcome: DeliveryOutcome::Queued, thread_id: Some("th".into()), joined_task: None, reason: None }]);
        assert_eq!(read(&inbox, &id).unwrap().state, TaskState::WaitingForTurn);
    }

    fn finish(inbox: &Inbox, id: &str, items: serde_json::Value) {
        append(inbox, id, &[
            TaskEvent::Dispatch { task_id: id.into(), thread_id: "th".into(), workspace_path: "E:\\p".into(), model: None, at: "now".into() },
            TaskEvent::Tool { tool_use_id: "t".into(), name: "TaskUpdate".into(), input: json!({}) },
            TaskEvent::ToolResult { tool_use_id: "t".into(), name: "TaskUpdate".into(), ok: true, truncated_from: None,
                content: json!({ "items": items }).to_string() },
            TaskEvent::Text { text: "Paused. Tell me to continue.".into() },
            TaskEvent::Result { subtype: ResultKind::Success, result: None, error: None, duration_ms: 5_000, num_turns: 3 },
        ]);
    }

    #[test]
    fn a_turn_that_ended_with_its_checklist_open_is_not_done() {
        // Field report re-test, gap 3: "Paused. I won't make further changes
        // until you tell me to continue" read as `done`.
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        finish(&inbox, &id, json!([
            { "id": "1", "content": "Build the screen", "status": "completed" },
            { "id": "2", "content": "Add automation tests", "status": "pending" }
        ]));
        let progress = read(&inbox, &id).unwrap();
        assert_eq!(progress.state, TaskState::WaitingForUser);
        assert!(progress.state.is_final(), "wait must return for it");
        assert!(render(&progress, "").contains("1 of 2 done"));

        // All ticked: really done.
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        finish(&inbox, &id, json!([{ "id": "1", "content": "Build", "status": "completed" }]));
        assert_eq!(read(&inbox, &id).unwrap().state, TaskState::Done);
    }

    #[test]
    fn a_follow_up_is_linked_both_ways_and_carries_the_checklist() {
        // Gaps 2 and 4: the person typed "continue" in the window; the caller
        // following the first task must find the turn, with the open list.
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let first = write(&inbox);
        inbox.claim(&first).unwrap();
        finish(&inbox, &first, json!([
            { "id": "1", "content": "Build the screen", "status": "completed" },
            { "id": "2", "content": "Add automation tests", "status": "pending" }
        ]));

        let follow = super::super::followup::open(&inbox, "th", "E:\\p", "continue", None).unwrap();
        append(&inbox, &follow.id, &[TaskEvent::Dispatch {
            task_id: follow.id.clone(), thread_id: "th".into(), workspace_path: "E:\\p".into(), model: None, at: "now".into(),
        }]);

        let parent = read(&inbox, &first).unwrap();
        assert_eq!(parent.followed_by, vec![follow.id.clone()]);
        assert_eq!(parent.followup_state, Some(TaskState::Running));
        assert!(render(&parent, "").contains(&format!("task {}, is running", follow.id)));

        let child = read(&inbox, &follow.id).unwrap();
        assert_eq!(child.follows.as_deref(), Some(first.as_str()));
        assert!(child.todo_carried);
        assert_eq!(child.todo.len(), 2);
        assert!(render(&child, "").contains("typed this in the Agent Window"));
    }

    #[test]
    fn a_long_answer_is_a_file_and_the_report_says_it_shows_a_preview() {
        // Field report 2026-12-14: a 68,225-character answer reached the caller
        // as 16,384 bytes with nothing saying so.
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let id = write(&inbox);
        inbox.claim(&id).unwrap();
        let answer = format!("{}| Decision: settings:manage also controls mail.", "| De | x |\n".repeat(6_500));
        append(&inbox, &id, &[
            TaskEvent::Dispatch { task_id: id.clone(), thread_id: "th".into(), workspace_path: "E:\\p".into(), model: None, at: "now".into() },
            TaskEvent::Text { text: answer.clone() },
            TaskEvent::Result { subtype: ResultKind::Success, result: Some(answer.clone()), error: None, duration_ms: 9, num_turns: 1 },
        ]);
        let progress = read(&inbox, &id).unwrap();
        let file = progress.answer_file.clone().expect("the answer is written to a file");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), answer);
        assert_eq!(progress.result_chars, Some(answer.chars().count()));

        let text = render(&progress, "");
        assert!(text.contains("PREVIEW ONLY"), "{text}");
        assert!(text.contains(&format!("Whole final answer ({} characters): {file}", answer.chars().count())));
        assert!(!text.contains("settings:manage"), "the preview is only the start");

        inbox.remove(&id).unwrap();
        assert!(!inbox.deliverables_dir(&id).exists(), "removing a task removes its files");
    }

    #[test]
    fn times_are_shown_in_local_time_with_the_offset() {
        let shown = local_time("2026-11-07T23:19:52Z");
        // The offset is this machine's; the shape is fixed.
        assert!(shown.len() == "2026-11-08 05:19:52 +06:00".len(), "{shown}");
        assert!(shown.contains(':') && (shown.contains('+') || shown.contains('-')));
        assert_eq!(local_time("not a time"), "not a time");
    }

    #[test]
    fn durations_read_as_time() {
        assert_eq!(human_duration(4_200), "4s");
        assert_eq!(human_duration(63_000), "1m 3s");
        assert_eq!(human_duration(3_780_000), "1h 3m");
    }
}
