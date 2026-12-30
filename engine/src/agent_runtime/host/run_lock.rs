//! One conversation, one engine at a time, across programs.
//!
//! The desktop app and the terminal app (`aurora --cli`) each run their own
//! engine on the same chats (Alvan, 2026-12-10: the terminal is native, like
//! the window, and does not join the app through a local address). Inside one
//! engine a conversation's mutex already keeps its turns one after another.
//! Between two engines nothing did: both could append to one
//! `conversation.jsonl` at once and leave a tool call without its result, or
//! one could rewrite the file (a compaction, a Retry) under the other's
//! running turn.
//!
//! A turn, a compaction and a rewind therefore hold an operating-system lock
//! on a small file in the conversation's folder for as long as they run. The
//! system releases it when the handle closes, so a crashed or killed engine
//! never leaves a chat stuck. The file itself stays (it is empty): removing it
//! on release would let a program that opened it a moment earlier lock a file
//! that no longer has a name, beside a second program locking the new one.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use crate::agent_runtime::error::RuntimeError;
use crate::agent_runtime::session_store::SessionStore;

/// What a person reads when the chat is running in another Aurora.
pub const BUSY_ELSEWHERE: &str = "This chat is running in another Aurora on this PC (the desktop \
     app or a terminal). Wait for it to finish there, or stop it there, then send again.";

/// Held while this engine works on a conversation. Dropping it lets another
/// engine in.
#[derive(Debug)]
pub struct RunLock {
    /// `None` when the lock file could not be opened: the turn runs anyway
    /// (see [`RunLock::acquire`]).
    _file: Option<File>,
}

impl RunLock {
    /// Take the conversation's lock, or say that another engine has it.
    ///
    /// Only "another engine holds it" refuses the work. A lock file that
    /// cannot be made or locked for any other reason (a read-only folder, a
    /// file system without locks) is logged and the work goes on unguarded:
    /// the guard exists to stop two engines crossing, and it must not be the
    /// reason one engine cannot run at all.
    pub fn acquire(store: &SessionStore, thread_id: &str) -> Result<Self, RuntimeError> {
        match store.run_lock_path(thread_id) {
            Some(path) => Self::acquire_at(&path),
            // The old flat layout has no folder per conversation; nothing new
            // is written there.
            None => Ok(Self { _file: None }),
        }
    }

    fn acquire_at(path: &Path) -> Result<Self, RuntimeError> {
        let unguarded = |what: &str, error: &dyn std::fmt::Display| {
            crate::logging::log_warn(
                "agent_runtime.run_lock",
                &format!("{what} {} ({error}); running without the cross-program guard", path.display()),
            );
            Self { _file: None }
        };
        if let Some(parent) = path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                return Ok(unguarded("could not make the folder for", &error));
            }
        }
        let file = match OpenOptions::new().create(true).truncate(false).write(true).open(path) {
            Ok(file) => file,
            Err(error) => return Ok(unguarded("could not open", &error)),
        };
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: Some(file) }),
            Err(TryLockError::WouldBlock) => Err(RuntimeError::BusyElsewhere(BUSY_ELSEWHERE.to_string())),
            Err(TryLockError::Error(error)) => Ok(unguarded("could not lock", &error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second handle on the same file stands in for a second program: the
    /// system's file locks are per handle, which is also why a turn must drop
    /// its lock before the next turn of the same engine takes one.
    #[test]
    fn a_held_lock_refuses_a_second_taker_and_frees_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat").join("running.lock");

        let first = RunLock::acquire_at(&path).expect("free at first");
        let refused = RunLock::acquire_at(&path).expect_err("held");
        assert!(matches!(refused, RuntimeError::BusyElsewhere(_)));
        assert_eq!(refused.to_string(), BUSY_ELSEWHERE, "shown to the person as it is, no prefix");

        drop(first);
        RunLock::acquire_at(&path).expect("free again once the holder is gone");
        assert!(path.exists(), "the file stays; only the lock is released");
    }

    #[test]
    fn a_lock_file_that_cannot_be_opened_does_not_stop_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        // A folder where the lock file should be: opening it for writing fails.
        let path = dir.path().join("running.lock");
        std::fs::create_dir_all(&path).unwrap();
        let lock = RunLock::acquire_at(&path).expect("unguarded, not refused");
        assert!(lock._file.is_none());
    }

    #[test]
    fn the_flat_layout_has_no_lock() {
        let dir = tempfile::tempdir().unwrap();
        let flat = SessionStore::new(dir.path().to_path_buf());
        assert!(flat.run_lock_path("t1").is_none());
        RunLock::acquire(&flat, "t1").expect("nothing to hold");
        let folder = SessionStore::new_folder(dir.path().join("Chats"));
        assert_eq!(folder.run_lock_path("t1"), Some(dir.path().join("Chats").join("t1").join("running.lock")));
    }
}
