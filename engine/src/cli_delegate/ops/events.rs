//! Every task's changes as they happen, one JSON line each: `aurora events`.
//!
//! [`super::progress::wait`] follows ONE task. A caller that fans work out to
//! several projects at once (Claude Code's `aurora-link` mod) needs to hear
//! about all of them, from one process, for as long as it runs. This is that
//! stream: a line when a task appears, starts, asks a question, or ends.
//!
//! ## Cheap to leave running
//!
//! The folder is checked every [`POLL`], but a task is only re-read when one of
//! its three files changed size or time ([`Signature`]). A quiet inbox costs a
//! directory listing a second; a running task costs one transcript read per
//! append batch.
//!
//! ## What counts as a change
//!
//! The task's state, and the question it waits on (a second question is news
//! even though the state stays `waiting_for_answer`). Tool calls and text are
//! not: a caller wanting those follows the task with `aurora watch`.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::Serialize;

use super::super::inbox::Inbox;
use super::super::task::{CLAIMED_SUFFIX, TASK_SUFFIX};
use super::deliverables::CanvasDoc;
use super::progress::{self, TaskProgress, TaskState};
use super::question::PendingQuestion;

/// How often the folder is looked at.
pub const POLL: Duration = Duration::from_millis(1000);

/// The longest final answer carried on a line; the whole one is in the
/// line's `answerFile`.
const RESULT_MAX_CHARS: usize = 4000;

/// What a line says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// The stream is up; `tasks` lines follow only with `--snapshot`.
    Ready,
    /// A task already there when the stream started (`--snapshot`).
    Existing,
    /// A task the stream had not seen.
    New,
    /// A task's state or question changed.
    Changed,
}

/// One line of `aurora events`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLine {
    pub event: EventKind,
    /// RFC3339, when this line was written.
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<TaskState>,
    /// The run will not change any more (done, failed, stopped, paused).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_final: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Who sent it: an MCP client's name ("claude-code") or `--from`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<PendingQuestion>,
    /// The final answer, cut at [`RESULT_MAX_CHARS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub result_truncated: bool,
    /// Characters in the whole final answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_chars: Option<usize>,
    /// The file holding the whole final answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_file: Option<String>,
    /// Canvas documents the task presented, with their files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub canvas: Vec<CanvasDoc>,
    /// Why an answer or Canvas file is missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deliverables_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Files the task changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_files: Option<usize>,
}

impl EventLine {
    fn bare(event: EventKind) -> Self {
        Self {
            event,
            at: chrono::Utc::now().to_rfc3339(),
            task_id: None,
            state: None,
            is_final: None,
            workspace_path: None,
            thread_id: None,
            model: None,
            sender: None,
            elapsed_ms: None,
            question: None,
            result: None,
            result_truncated: false,
            result_chars: None,
            answer_file: None,
            canvas: Vec::new(),
            deliverables_error: None,
            error: None,
            changed_files: None,
        }
    }

    fn of(event: EventKind, progress: &TaskProgress, sender: Option<String>) -> Self {
        let (result, result_truncated) = match &progress.result {
            Some(text) if text.chars().count() > RESULT_MAX_CHARS => {
                (Some(text.chars().take(RESULT_MAX_CHARS).collect()), true)
            }
            other => (other.clone(), false),
        };
        Self {
            task_id: Some(progress.task_id.clone()),
            state: Some(progress.state),
            is_final: Some(progress.state.is_final()),
            workspace_path: progress.workspace_path.clone(),
            thread_id: progress.thread_id.clone(),
            model: progress.model.clone(),
            sender,
            elapsed_ms: progress.elapsed_ms,
            question: progress.question.clone(),
            result,
            result_truncated,
            result_chars: progress.result_chars,
            answer_file: progress.answer_file.clone(),
            canvas: progress.canvas.clone(),
            deliverables_error: progress.deliverables_error.clone(),
            error: progress.error.clone(),
            changed_files: Some(progress.changes.len()),
            ..Self::bare(event)
        }
    }
}

/// A task's files as size and time: unchanged means not worth re-reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Signature([Option<(u64, SystemTime)>; 3]);

fn file_sig(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

fn signature(inbox: &Inbox, id: &str) -> Signature {
    Signature([
        file_sig(&inbox.task_path(id)),
        file_sig(&inbox.claimed_path(id)),
        file_sig(&inbox.transcript_path(id)),
    ])
}

/// What makes a change worth a line: the state and the open question.
fn state_key(progress: &TaskProgress) -> String {
    format!(
        "{}|{}",
        progress.state.as_str(),
        progress.question.as_ref().map_or("", |q| q.tool_use_id.as_str())
    )
}

/// Every task id in the folder, from its request file, waiting or claimed.
pub fn task_ids(inbox: &Inbox) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(inbox.dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_suffix(TASK_SUFFIX)
                .or_else(|| name.strip_suffix(CLAIMED_SUFFIX))
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn sender_of(inbox: &Inbox, id: &str) -> Option<String> {
    progress::request_of(inbox, id).and_then(|r| r.sender.name)
}

fn sender_matches(sender: Option<&str>, from: Option<&str>) -> bool {
    match from {
        None => true,
        Some(want) => sender.is_some_and(|s| s.eq_ignore_ascii_case(want)),
    }
}

/// The stream's memory between two looks at the folder.
#[derive(Default)]
pub struct Watch {
    seen: HashMap<String, (Signature, String)>,
}

impl Watch {
    /// The first look: remember every task as it is now. With `snapshot`,
    /// return a line for each one still in progress.
    pub fn start(&mut self, inbox: &Inbox, from: Option<&str>, snapshot: bool) -> Vec<EventLine> {
        let mut out = Vec::new();
        for id in task_ids(inbox) {
            let sig = signature(inbox, &id);
            let Some(progress) = progress::read(inbox, &id) else { continue };
            let sender = sender_of(inbox, &id);
            if snapshot && !progress.state.is_final() && sender_matches(sender.as_deref(), from) {
                out.push(EventLine::of(EventKind::Existing, &progress, sender));
            }
            self.seen.insert(id, (sig, state_key(&progress)));
        }
        out
    }

    /// One look: a line per task that is new or whose state or question moved.
    pub fn step(&mut self, inbox: &Inbox, from: Option<&str>) -> Vec<EventLine> {
        let mut out = Vec::new();
        for id in task_ids(inbox) {
            let sig = signature(inbox, &id);
            let known = self.seen.get(&id).cloned();
            if known.as_ref().is_some_and(|(s, _)| *s == sig) {
                continue;
            }
            let Some(progress) = progress::read(inbox, &id) else { continue };
            let key = state_key(&progress);
            let kind = match &known {
                None => Some(EventKind::New),
                Some((_, old)) if *old != key => Some(EventKind::Changed),
                Some(_) => None,
            };
            if let Some(kind) = kind {
                let sender = sender_of(inbox, &id);
                if sender_matches(sender.as_deref(), from) {
                    out.push(EventLine::of(kind, &progress, sender));
                }
            }
            self.seen.insert(id, (sig, key));
        }
        out
    }
}

/// The `ready` line the stream opens with.
pub fn ready_line() -> EventLine {
    EventLine::bare(EventKind::Ready)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_delegate::task::{
        ResultKind, SenderChannel, TaskEvent, TaskMode, TaskOrigin, TaskRequest, TaskSender,
        TASK_FORMAT_VERSION,
    };

    /// Written by the inbox's own writer, as `aurora agent` writes it.
    fn write_task(inbox: &Inbox, id: &str, sender: &str) {
        let request = TaskRequest {
            version: TASK_FORMAT_VERSION,
            id: id.to_string(),
            created_at: "2026-12-01T10:00:00Z".to_string(),
            prompt: "do it".to_string(),
            workspace_path: r"E:\proj".to_string(),
            thread_id: None,
            provider_id: None,
            model: None,
            mode: TaskMode::Agent,
            out_path: None,
            origin: TaskOrigin { pid: 1, cwd: None, host: None },
            sender: TaskSender {
                channel: SenderChannel::Mcp,
                name: Some(sender.to_string()),
                version: None,
            },
            delivery: Default::default(),
            follows: None,
        };
        inbox.write_request(&request).unwrap();
    }

    fn append(inbox: &Inbox, id: &str, event: &TaskEvent) {
        let mut t = inbox.transcript(id).unwrap();
        t.append(event).unwrap();
    }

    #[test]
    fn a_new_task_then_its_ending_are_two_lines() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let mut watch = Watch::default();
        assert!(watch.start(&inbox, None, false).is_empty());

        write_task(&inbox, "t1", "claude-code");
        let lines = watch.step(&inbox, None);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].event, EventKind::New);
        assert_eq!(lines[0].state, Some(TaskState::Queued));
        assert_eq!(lines[0].sender.as_deref(), Some("claude-code"));

        // Nothing moved: no line.
        assert!(watch.step(&inbox, None).is_empty());

        std::fs::rename(inbox.task_path("t1"), inbox.claimed_path("t1")).unwrap();
        append(
            &inbox,
            "t1",
            &TaskEvent::Result {
                subtype: ResultKind::Success,
                result: Some("All green.".into()),
                error: None,
                duration_ms: 1200,
                num_turns: 1,
            },
        );
        let lines = watch.step(&inbox, None);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].event, EventKind::Changed);
        assert_eq!(lines[0].state, Some(TaskState::Done));
        assert_eq!(lines[0].is_final, Some(true));
        assert_eq!(lines[0].result.as_deref(), Some("All green."));
    }

    #[test]
    fn the_sender_filter_keeps_only_that_senders_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let mut watch = Watch::default();
        watch.start(&inbox, Some("claude-code"), false);
        write_task(&inbox, "mine", "claude-code");
        write_task(&inbox, "theirs", "codex");
        let lines = watch.step(&inbox, Some("claude-code"));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].task_id.as_deref(), Some("mine"));
    }

    #[test]
    fn the_snapshot_lists_only_unfinished_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        write_task(&inbox, "waiting", "claude-code");
        let mut watch = Watch::default();
        let lines = watch.start(&inbox, None, true);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].event, EventKind::Existing);
    }
}
