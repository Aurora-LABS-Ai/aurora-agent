//! Turns the person starts in a conversation that a task began.
//!
//! A task opens or continues a conversation, and the person can step in
//! there: Aurora pauses, they type "continue", a new turn runs. That turn came
//! from the window, so it had no task id, and everything a caller follows a
//! task with (progress, wait, watch, changes) was blind to it, at exactly the
//! moment the caller most needed to see what happened (field report re-test,
//! gap 2).
//!
//! So a turn started in a conversation that belongs to a task is recorded as
//! a **follow-up task**: a request written already claimed, `follows` naming
//! the task before it, `sender` saying the user typed it. The runtime binds the
//! turn to it like any dispatched task (`turn_driver`), so it gets a transcript
//! and a result, and the caller finds it from the task it was following
//! ([`followed_by`]) or from the conversation ([`latest_for_thread`]).

use std::fs;
use std::io::{BufRead, BufReader};

use super::super::inbox::{Inbox, InboxError};
use super::super::task::{
    new_task_id, Delivery, SenderChannel, TaskEvent, TaskMode, TaskOrigin, TaskRequest, TaskSender,
    TASK_FORMAT_VERSION, TRANSCRIPT_SUFFIX,
};

/// How many lines into a transcript the `dispatch` line can be. A queued or
/// handed-over task writes a `delivery` line (and maybe a notice) first.
const DISPATCH_SEARCH_LINES: usize = 4;

/// The conversation a task's turn ran in, from its transcript's opening lines.
fn thread_of(inbox: &Inbox, task_id: &str) -> Option<String> {
    let file = fs::File::open(inbox.transcript_path(task_id)).ok()?;
    BufReader::new(file)
        .lines()
        .take(DISPATCH_SEARCH_LINES)
        .map_while(Result::ok)
        .find_map(|line| match serde_json::from_str::<TaskEvent>(&line) {
            Ok(TaskEvent::Dispatch { thread_id, .. }) => Some(thread_id),
            _ => None,
        })
}

/// Every task id with a transcript, newest first (ids lead with the time).
fn ids_newest_first(inbox: &Inbox) -> Vec<String> {
    let Ok(entries) = fs::read_dir(inbox.dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .strip_suffix(TRANSCRIPT_SUFFIX)
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    ids.reverse();
    ids
}

/// The newest task whose turn ran in `thread_id`, follow-ups included.
pub fn latest_for_thread(inbox: &Inbox, thread_id: &str) -> Option<String> {
    ids_newest_first(inbox)
        .into_iter()
        .find(|id| thread_of(inbox, id).as_deref() == Some(thread_id))
}

/// The follow-up tasks recorded after `task_id`, oldest first.
pub fn followed_by(inbox: &Inbox, task_id: &str) -> Vec<String> {
    let mut ids: Vec<String> = inbox
        .claimed_ids()
        .into_iter()
        .filter(|id| {
            inbox
                .read_request(&inbox.claimed_path(id))
                .ok()
                .and_then(|request| request.follows)
                .as_deref()
                == Some(task_id)
        })
        .collect();
    ids.sort();
    ids
}

/// Record a turn the person started in a task's conversation as a follow-up
/// task, ready for the runtime to bind. `None` when the conversation belongs
/// to no task (the common case: an ordinary chat), or the record could not be
/// written, in which case the turn simply runs unrecorded.
pub fn open(
    inbox: &Inbox,
    thread_id: &str,
    workspace_path: &str,
    prompt: &str,
    model: Option<&str>,
) -> Option<TaskRequest> {
    let follows = latest_for_thread(inbox, thread_id)?;
    let (provider_id, model) = match model.and_then(|pin| pin.split_once(':')) {
        Some((provider, key)) => (Some(provider.to_string()), Some(key.to_string())),
        None => (None, None),
    };
    let request = TaskRequest {
        version: TASK_FORMAT_VERSION,
        id: new_task_id(),
        created_at: chrono::Utc::now().to_rfc3339(),
        prompt: prompt.to_string(),
        workspace_path: workspace_path.to_string(),
        thread_id: Some(thread_id.to_string()),
        provider_id,
        model,
        mode: TaskMode::Agent,
        out_path: None,
        origin: TaskOrigin::capture(),
        sender: TaskSender { channel: SenderChannel::Window, name: None, version: None },
        delivery: Delivery::AfterTurn,
        follows: Some(follows),
    };
    match write_claimed(inbox, &request) {
        Ok(()) => Some(request),
        Err(error) => {
            crate::logging::log_warn(
                "cli.followup",
                &format!("could not record the turn in {thread_id} as a follow-up: {error}"),
            );
            None
        }
    }
}

/// Write a request straight into the claimed state: nothing else is to pick
/// it up, the runtime is about to run it. Transcript first, as for any
/// request, so a reader never finds a request without one.
fn write_claimed(inbox: &Inbox, request: &TaskRequest) -> Result<(), InboxError> {
    fs::create_dir_all(inbox.dir())?;
    let transcript = inbox.transcript_path(&request.id);
    if !transcript.exists() {
        fs::File::create(&transcript)?;
    }
    let path = inbox.claimed_path(&request.id);
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_string_pretty(request)?)?;
    fs::rename(&temp, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatched(inbox: &Inbox, id: &str, thread: &str) {
        let mut transcript = inbox.transcript(id).unwrap();
        transcript
            .append(&TaskEvent::Dispatch {
                task_id: id.into(),
                thread_id: thread.into(),
                workspace_path: "E:\\p".into(),
                model: None,
                at: "now".into(),
            })
            .unwrap();
    }

    #[test]
    fn an_ordinary_chat_gets_no_follow_up() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        dispatched(&inbox, "20261108T010000-aaaaaa", "thread-of-a-task");
        assert!(open(&inbox, "some-other-chat", "E:\\p", "continue", None).is_none());
    }

    #[test]
    fn a_turn_in_a_tasks_conversation_follows_the_newest_task_there() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        dispatched(&inbox, "20261108T010000-aaaaaa", "th");
        dispatched(&inbox, "20261108T020000-bbbbbb", "th");

        let follow = open(&inbox, "th", "E:\\p", "continue", Some("fireworks:glm-5.2")).expect("recorded");
        assert_eq!(follow.follows.as_deref(), Some("20261108T020000-bbbbbb"));
        assert_eq!(follow.sender.channel, SenderChannel::Window);
        assert_eq!(follow.model_pin().as_deref(), Some("fireworks:glm-5.2"));
        // Claimed, not pending: nothing else may pick it up and run it again.
        assert!(inbox.claimed_path(&follow.id).exists());
        assert!(inbox.pending().unwrap().is_empty());
        assert_eq!(followed_by(&inbox, "20261108T020000-bbbbbb"), vec![follow.id.clone()]);
    }

    #[test]
    fn the_newest_task_for_a_conversation_includes_follow_ups() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        dispatched(&inbox, "20261108T010000-aaaaaa", "th");
        dispatched(&inbox, "20261108T030000-cccccc", "th");
        dispatched(&inbox, "20261108T040000-dddddd", "elsewhere");
        assert_eq!(latest_for_thread(&inbox, "th").as_deref(), Some("20261108T030000-cccccc"));
    }
}
