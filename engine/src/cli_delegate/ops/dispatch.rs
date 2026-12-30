//! Sending a task, and knowing straight away what Aurora did with it.
//!
//! The request is a file, so writing it says nothing about whether it will
//! run. A follow-up into a busy conversation used to get a task id back as if
//! accepted and fail a moment later, seen only by whoever looked next. Now
//! [`send`] writes the request and then waits a few seconds for the running
//! app's first word on it ([`receipt`]): started, waiting for the running
//! turn, given to the running turn, or refused and why.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::super::catalog::Catalog;
use super::super::inbox::Inbox;
use super::super::task::{
    new_task_id, Delivery, DeliveryOutcome, ResultKind, TaskEvent, TaskMode, TaskOrigin,
    TaskRequest, TaskSender, TASK_FORMAT_VERSION,
};
use super::super::threads::Threads;
use super::transcript;

/// Everything a dispatch needs, resolved.
#[derive(Debug, Clone)]
pub struct DispatchOrder {
    pub prompt: String,
    pub workspace: PathBuf,
    /// `None` starts a new conversation.
    pub thread_id: Option<String>,
    /// `(provider_id, model_key)`, or `None` for the window's selection.
    pub model: Option<(String, String)>,
    pub mode: TaskMode,
    pub delivery: Delivery,
    pub sender: TaskSender,
    pub out_path: Option<String>,
}

/// What Aurora did with a task, as far as it had said when [`receipt`] stopped
/// waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receipt {
    /// Its turn began.
    Started { thread_id: String },
    /// Its conversation is busy; it runs when the current turn ends.
    Queued { thread_id: Option<String> },
    /// Given to the running turn as a mid-turn message; this task is over.
    IntoTurn { thread_id: Option<String>, joined_task: Option<String> },
    /// Refused, or failed before starting.
    Rejected { reason: String },
    /// Nothing has picked it up yet: the app is starting, or not running.
    NotPickedUp,
}

impl Receipt {
    /// The word a caller branches on.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Started { .. } => "started",
            Self::Queued { .. } => "queued",
            Self::IntoTurn { .. } => "into_turn",
            Self::Rejected { .. } => "rejected",
            Self::NotPickedUp => "not_picked_up",
        }
    }
}

/// Write the request. The caller decides how long to wait for a receipt.
pub fn send(inbox: &Inbox, order: DispatchOrder) -> Result<TaskRequest, String> {
    let request = TaskRequest {
        version: TASK_FORMAT_VERSION,
        id: new_task_id(),
        created_at: chrono::Utc::now().to_rfc3339(),
        prompt: order.prompt,
        workspace_path: order.workspace.to_string_lossy().into_owned(),
        thread_id: order.thread_id,
        provider_id: order.model.as_ref().map(|(provider, _)| provider.clone()),
        model: order.model.map(|(_, model)| model),
        mode: order.mode,
        out_path: order.out_path,
        origin: TaskOrigin::capture(),
        sender: order.sender,
        delivery: order.delivery,
        follows: None,
    };
    inbox
        .write_request(&request)
        .map_err(|error| format!("Aurora could not be given the task: {error}"))?;
    Ok(request)
}

/// The app's first word on a task, waiting up to `wait` for it.
pub fn receipt(inbox: &Inbox, task_id: &str, wait: Duration) -> Receipt {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(found) = first_word(&transcript::read_all(inbox, task_id)) {
            return found;
        }
        if Instant::now() >= deadline {
            return Receipt::NotPickedUp;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// The receipt the transcript's opening lines amount to, if they say yet.
///
/// A hand-over into the running turn is a receipt as soon as it is written:
/// the turn reads it at its next tool call, which can be a while. If that turn
/// ends first, the task runs as its own turn and a `dispatch` line follows,
/// which then reads as started.
fn first_word(events: &[TaskEvent]) -> Option<Receipt> {
    let mut queued = None;
    let mut into = None;
    for event in events {
        match event {
            TaskEvent::Dispatch { thread_id, .. } => {
                return Some(Receipt::Started { thread_id: thread_id.clone() })
            }
            TaskEvent::Delivery { outcome: DeliveryOutcome::Queued, thread_id, .. } => {
                queued = Some(thread_id.clone());
            }
            TaskEvent::Delivery { outcome: DeliveryOutcome::IntoTurn, thread_id, joined_task, .. } => {
                into = Some((thread_id.clone(), joined_task.clone()));
            }
            TaskEvent::Result { subtype, error, .. } => {
                if let (Some((thread_id, joined_task)), ResultKind::Success) = (into.clone(), subtype) {
                    return Some(Receipt::IntoTurn { thread_id, joined_task });
                }
                return Some(Receipt::Rejected {
                    reason: match subtype {
                        ResultKind::Cancelled => "It was stopped before it began.".to_string(),
                        _ => error.clone().unwrap_or_else(|| "No reason was given.".to_string()),
                    },
                });
            }
            _ => {}
        }
    }
    if let Some((thread_id, joined_task)) = into {
        return Some(Receipt::IntoTurn { thread_id, joined_task });
    }
    queued.map(|thread_id| Receipt::Queued { thread_id })
}

// ── Resolution, shared by both doors ────────────────────────────────────────

/// An absolute folder to run in: the explicit path, else `fallback` (the
/// project the window has open, or the terminal's working directory).
///
/// Never the MCP process's own working directory: that is wherever the
/// client launched it, unrelated to what the person in front of Aurora is
/// doing.
pub fn resolve_workspace(explicit: Option<&str>, fallback: Option<&str>) -> Result<PathBuf, String> {
    let candidate = match explicit.or(fallback) {
        Some(path) => PathBuf::from(path),
        None => {
            return Err(
                "Aurora does not have a project open, so there is nowhere to run this. Pass an \
                 absolute path, or ask the user to open a project in the Agent Window."
                    .to_string(),
            )
        }
    };
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir()
            .map_err(|error| format!("could not resolve {}: {error}", candidate.display()))?
            .join(candidate)
    };
    if !absolute.is_dir() {
        return Err(format!(
            "{} is not a folder on this machine. Pass the absolute path of the project.",
            absolute.display()
        ));
    }
    Ok(absolute)
}

/// A model name to `(provider_id, model_key)`. `Ok(None)` for no name.
///
/// `provider:model` splits; a bare name served by several providers is
/// refused, never guessed: the same name can be two models at two prices.
pub fn resolve_model(query: Option<&str>) -> Result<Option<(String, String)>, String> {
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(None);
    };
    let catalog = Catalog::load().map_err(|error| {
        format!(
            "Aurora's model list could not be read: {error}. Dispatch without a model to use \
             whatever the Agent Window has selected."
        )
    })?;
    let (provider, name) = match query.split_once(':') {
        Some((provider, name)) => (Some(provider.trim().to_string()), name.trim().to_string()),
        None => (None, query.to_string()),
    };
    catalog
        .resolve(&name, provider.as_deref())
        .map(|entry| Some((entry.provider_id, entry.model_key)))
        .map_err(|error| error.to_string())
}

/// `new` / `latest` / a thread id or prefix, to a thread id or `None`.
pub fn resolve_conversation(query: Option<&str>, workspace: &Path) -> Result<Option<String>, String> {
    let query = match query.map(str::trim) {
        None | Some("") => return Ok(None),
        Some(query) if query.eq_ignore_ascii_case("new") => return Ok(None),
        Some(query) => query,
    };
    let scope = workspace.to_string_lossy().into_owned();
    let threads = Threads::load(Some(&scope))
        .map_err(|error| format!("Aurora's conversations could not be read: {error}"))?;
    if query.eq_ignore_ascii_case("latest") {
        return match threads.latest() {
            Some(summary) => Ok(Some(summary.id.clone())),
            None => Err(format!(
                "There are no conversations yet in {scope}, so there is nothing to continue. \
                 Start a new one instead."
            )),
        };
    }
    threads
        .resolve(query)
        .map(|summary| Some(summary.id))
        .map_err(|error| error.to_string())
}

/// What a dispatch with `delivery` would do to a conversation that is busy,
/// for a status line.
pub fn busy_rule(delivery: Delivery) -> &'static str {
    match delivery {
        Delivery::AfterTurn => "waits for the running turn to end, then starts its own turn",
        Delivery::IntoTurn => "joins the running turn at its next tool call, like a message typed mid-turn",
        Delivery::FailIfBusy => "is refused",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatch_line() -> TaskEvent {
        TaskEvent::Dispatch {
            task_id: "t".into(),
            thread_id: "th".into(),
            workspace_path: "E:\\p".into(),
            model: None,
            at: "now".into(),
        }
    }

    #[test]
    fn nothing_yet_means_not_picked_up() {
        assert_eq!(first_word(&[]), None);
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        assert_eq!(receipt(&inbox, "t", Duration::from_millis(1)), Receipt::NotPickedUp);
    }

    #[test]
    fn a_dispatch_line_is_a_start() {
        assert_eq!(first_word(&[dispatch_line()]), Some(Receipt::Started { thread_id: "th".into() }));
    }

    #[test]
    fn a_queued_task_that_then_starts_reads_as_started() {
        let queued = TaskEvent::Delivery {
            outcome: DeliveryOutcome::Queued,
            thread_id: Some("th".into()),
            joined_task: None,
            reason: None,
        };
        assert_eq!(first_word(&[queued.clone()]), Some(Receipt::Queued { thread_id: Some("th".into()) }));
        assert_eq!(first_word(&[queued, dispatch_line()]), Some(Receipt::Started { thread_id: "th".into() }));
    }

    #[test]
    fn a_refusal_carries_its_reason() {
        let refused = TaskEvent::Result {
            subtype: ResultKind::Error,
            result: None,
            error: Some("That conversation is busy.".into()),
            duration_ms: 0,
            num_turns: 0,
        };
        assert_eq!(
            first_word(&[refused]),
            Some(Receipt::Rejected { reason: "That conversation is busy.".into() })
        );
    }

    #[test]
    fn a_handover_into_the_running_turn_is_not_a_refusal() {
        let events = [
            TaskEvent::Delivery {
                outcome: DeliveryOutcome::IntoTurn,
                thread_id: Some("th".into()),
                joined_task: Some("first".into()),
                reason: None,
            },
            TaskEvent::Result { subtype: ResultKind::Success, result: None, error: None, duration_ms: 0, num_turns: 0 },
        ];
        assert_eq!(
            first_word(&events),
            Some(Receipt::IntoTurn { thread_id: Some("th".into()), joined_task: Some("first".into()) })
        );
    }

    #[test]
    fn a_workspace_that_is_not_a_folder_is_refused() {
        let error = resolve_workspace(Some(r"Z:\nope\not\here"), None).expect_err("refused");
        assert!(error.contains("not a folder"));
        let error = resolve_workspace(None, None).expect_err("refused");
        assert!(error.contains("open a project"));
    }

    #[test]
    fn a_new_conversation_needs_no_lookup() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(resolve_conversation(None, &here), Ok(None));
        assert_eq!(resolve_conversation(Some("NEW"), &here), Ok(None));
    }
}
