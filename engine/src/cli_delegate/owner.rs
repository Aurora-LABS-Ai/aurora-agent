//! Which running program a claimed task belongs to, said where another program
//! can see it.
//!
//! The native window and today's app watch one inbox. A task's cancel, its
//! answer and a follow-up to its conversation are files any watcher could take;
//! only the program running the task can act on them. That program holds a lock
//! on `<id>.owner` for as long as the task is open, and every other watcher
//! leaves that task's files alone. The system drops the lock when the program
//! dies, so nothing is ever left fenced off.
//!
//! Today's app writes no such file, so with no native window running nothing
//! here changes what it does. A build of today's app from before this file
//! existed knows nothing of it; `outside.rs` says what protects a task then.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::PathBuf;

use super::inbox::Inbox;
use super::ops::{progress, question};
use super::task::TaskEvent;
use super::cancel;

const OWNER_SUFFIX: &str = ".owner";

/// Held by the program running the task. Dropping it gives the task up.
#[derive(Debug)]
pub struct Owned {
    file: Option<File>,
    path: PathBuf,
}

impl Drop for Owned {
    fn drop(&mut self) {
        // Closed first: Windows does not remove an open file.
        self.file = None;
        if let Err(error) = std::fs::remove_file(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                crate::logging::log_warn(
                    "cli.owner",
                    &format!("could not remove {}: {error}", self.path.display()),
                );
            }
        }
    }
}

fn path(inbox: &Inbox, id: &str) -> PathBuf {
    inbox.dir().join(format!("{id}{OWNER_SUFFIX}"))
}

fn open(path: &PathBuf, create: bool) -> std::io::Result<File> {
    OpenOptions::new().write(true).create(create).truncate(false).open(path)
}

/// Say that this program runs `id`. `None` when another already does, or the
/// file cannot be made (logged).
pub fn own(inbox: &Inbox, id: &str) -> Option<Owned> {
    let path = path(inbox, id);
    let file = match open(&path, true) {
        Ok(file) => file,
        Err(error) => {
            crate::logging::log_warn("cli.owner", &format!("could not open {}: {error}", path.display()));
            return None;
        }
    };
    match file.try_lock() {
        Ok(()) => Some(Owned { file: Some(file), path }),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(error)) => {
            crate::logging::log_warn("cli.owner", &format!("could not lock {}: {error}", path.display()));
            None
        }
    }
}

/// Whether a running program holds `id`. Never true of a task this program
/// holds only in its own record: ask that first.
pub fn held_elsewhere(inbox: &Inbox, id: &str) -> bool {
    let Ok(file) = open(&path(inbox, id), false) else {
        return false;
    };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

/// The conversation a task runs in: the one it named, or the one its turn
/// opened.
pub fn thread_of(inbox: &Inbox, id: &str) -> Option<String> {
    if let Some(thread) = progress::request_of(inbox, id).and_then(|request| request.thread_id) {
        return Some(thread);
    }
    let body = std::fs::read_to_string(inbox.transcript_path(id)).ok()?;
    body.lines().find_map(|line| match serde_json::from_str::<TaskEvent>(line) {
        Ok(TaskEvent::Dispatch { thread_id, .. }) => Some(thread_id),
        _ => None,
    })
}

/// Whether another program is running a task in this conversation.
pub fn thread_held_elsewhere(inbox: &Inbox, thread_id: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(inbox.dir()) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        name.to_string_lossy().strip_suffix(OWNER_SUFFIX).is_some_and(|id| {
            held_elsewhere(inbox, id) && thread_of(inbox, id).as_deref() == Some(thread_id)
        })
    })
}

// ── What a watcher that owns none of these may take ──

/// The waiting answers that are this watcher's to deliver.
pub fn answers_to_take(inbox: &Inbox) -> Vec<String> {
    let mut ids = question::waiting_answers(inbox);
    ids.retain(|id| !held_elsewhere(inbox, id));
    ids
}

/// The cancels that are this watcher's to act on.
pub fn cancels_to_take(inbox: &Inbox) -> Vec<String> {
    let mut ids = cancel::pending(inbox);
    ids.retain(|id| !held_elsewhere(inbox, id));
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_held_until_its_owner_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        assert!(!held_elsewhere(&inbox, "t"));
        cancel::request(&inbox, "t").unwrap();
        let owned = own(&inbox, "t").expect("free");
        assert!(own(&inbox, "t").is_none());
        assert!(held_elsewhere(&inbox, "t"));
        assert!(cancels_to_take(&inbox).is_empty());
        drop(owned);
        assert!(!held_elsewhere(&inbox, "t"));
        assert!(!path(&inbox, "t").exists());
        assert_eq!(cancels_to_take(&inbox), ["t"]);
    }
}
