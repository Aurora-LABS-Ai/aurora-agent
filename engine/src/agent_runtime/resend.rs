//! "Send this again": Retry, and later editing a sent message, as one step.
//!
//! The older way cuts the saved chat and then sends, and anything that fails
//! between the two leaves the chat short. Here the turn itself does both at
//! the moment it would have recorded the message: the shortened chat **with**
//! the new message is written beside the file, flushed, and put in its place
//! in one step ([`Session::save_to_path`]). The saved chat is therefore always
//! either the old one whole or the new one whole. Only `conversation.jsonl` is
//! rewritten: a rewind touches no other file of the conversation.
//!
//! The old chat is copied aside first and kept a few days.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent_runtime::error::RuntimeError;
use crate::agent_runtime::session::Session;
use crate::agent_runtime::types::ConversationMessage;

/// How long an old chat stays beside the new one.
const KEPT_ASIDE: Duration = Duration::from_secs(3 * 24 * 60 * 60);
const ASIDE_PREFIX: &str = "conversation.before-resend-";

pub const CHANGED: &str = "This chat changed since it was shown, so nothing was sent and nothing was changed.";

/// The saved chat as it was when the person asked: how many messages, how
/// long, and its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStamp {
    pub messages: usize,
    pub bytes: u64,
    pub sha256: String,
}

impl ChatStamp {
    pub fn of(path: &Path) -> Result<Self, RuntimeError> {
        Ok(Self::of_content(&fs::read(path)?))
    }

    fn of_content(content: &[u8]) -> Self {
        Self {
            messages: content.split(|b| *b == b'\n').filter(|line| !line.is_empty()).count(),
            bytes: content.len() as u64,
            sha256: format!("{:x}", Sha256::digest(content)),
        }
    }
}

pub const HALF_WRITTEN: &str = "The end of this chat's file is still being written, perhaps by another \
     Aurora on this PC, so nothing was sent and nothing was changed.";

/// What one turn is to replace.
#[derive(Debug)]
pub struct Resend {
    /// The person's message to send again from, counted as Retry counts them
    /// (0 is the first).
    pub from_user_message: usize,
    pub seen: ChatStamp,
    done: AtomicBool,
    /// Set when the old chat was put back: the new reply had shown nothing.
    restored: AtomicBool,
}

impl Resend {
    #[must_use]
    pub fn new(from_user_message: usize, seen: ChatStamp) -> Self {
        Self {
            from_user_message,
            seen,
            done: AtomicBool::new(false),
            restored: AtomicBool::new(false),
        }
    }

    /// The file as it is on disk, before anything reads or repairs it: it must
    /// be the chat that was seen, and every line of it finished. A half-written
    /// last line is dropped when a chat is loaded, so the stamp alone would let
    /// this rewrite a line another program is still writing.
    pub fn check_file(&self, path: &Path) -> Result<(), RuntimeError> {
        let content = fs::read(path)?;
        if content.last().is_some_and(|byte| *byte != b'\n') {
            return Err(RuntimeError::InvalidState(HALF_WRITTEN.to_string()));
        }
        if ChatStamp::of_content(&content) != self.seen {
            return Err(RuntimeError::InvalidState(CHANGED.to_string()));
        }
        Ok(())
    }

    /// Whether the saved chat now is the new one.
    #[must_use]
    pub fn happened(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    /// In place of appending `message`: the chat cut before the chosen message,
    /// plus `message`, saved in one step. On any error the saved chat and the
    /// session are as they were.
    pub fn apply(&self, session: &mut Session, mut message: ConversationMessage) -> Result<(), RuntimeError> {
        let refuse = |why: String| RuntimeError::InvalidState(why);
        let path = session
            .journal_path()
            .ok_or_else(|| refuse("this chat has no saved file to send again in".to_string()))?;
        self.check_file(&path)?;
        let old = session.messages().to_vec();
        if session.truncate_before_user_message(self.from_user_message) == 0 {
            return Err(refuse("that message is not in this chat, so nothing was changed".to_string()));
        }
        let aside = match keep_aside(&path) {
            Ok(aside) => aside,
            Err(error) => {
                session.restore_history(old);
                return Err(refuse(format!(
                    "the old chat could not be kept aside, so nothing was changed: {error}"
                )));
            }
        };
        session.record_accounting(&mut message, true);
        session.push_unwritten(message);
        // Looked at once more when the new file is ready, just before it takes
        // the old one's place. The mark goes down there too: from that moment
        // a killed Aurora can be told the resend had not finished.
        let ready = || {
            self.check_file(&path)?;
            let written = ChatStamp::of(&path.with_extension("jsonl.tmp"))?;
            unfinished::mark(&path, &aside, &written)?;
            Ok(())
        };
        if let Err(error) = session.save_to_path_checked(&path, ready) {
            unfinished::clear(&path);
            session.restore_history(old);
            return Err(match error {
                RuntimeError::InvalidState(why) if why == CHANGED || why == HALF_WRITTEN => refuse(why),
                error => refuse(format!("the chat could not be saved, so nothing was changed: {error}")),
            });
        }
        self.done.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Whether the old chat was put back after the turn.
    #[must_use]
    pub fn restored(&self) -> bool {
        self.restored.load(Ordering::SeqCst)
    }

    /// After the turn, still under the chat's lock: if the new reply saved
    /// nothing a person can see, the old chat takes its place again, by the
    /// same one-step swap, and only if the file is what this engine wrote.
    pub fn settle(&self, session: &mut Session) {
        let Some(path) = session.journal_path() else { return };
        if !self.happened() {
            return;
        }
        if unfinished::shows_a_reply(session.messages(), self.from_user_message) {
            unfinished::clear(&path);
            return;
        }
        let ours = session
            .to_jsonl()
            .is_ok_and(|text| fs::read(&path).is_ok_and(|file| file == text.as_bytes()));
        match unfinished::put_back(&path, ours) {
            Ok(Some(old)) => {
                session.adopt(old);
                self.restored.store(true, Ordering::SeqCst);
            }
            Ok(None) => {}
            Err(error) => crate::logging::log_warn(
                "agent_runtime.resend",
                &format!("the earlier chat was not put back: {error}"),
            ),
        }
    }
}

/// A refusal or failure as a person reads it, without the runtime's label.
#[must_use]
pub fn plain(error: &RuntimeError) -> String {
    match error {
        RuntimeError::InvalidState(why) => why.clone(),
        other => other.to_string(),
    }
}

/// The one sentence when the old chat was put back.
#[must_use]
pub fn kept_sentence(error: &RuntimeError) -> String {
    let reason = if error.is_cancellation() {
        "Stopped before a new reply began".to_string()
    } else {
        plain(error)
    };
    format!("{}. Your earlier answer is kept.", reason.trim_end_matches('.'))
}

pub mod unfinished;

/// Copy the chat beside itself, flushed, and drop copies older than
/// [`KEPT_ASIDE`].
fn keep_aside(path: &Path) -> std::io::Result<PathBuf> {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let now = chrono::Utc::now().timestamp_millis();
    let aside = folder.join(format!("{ASIDE_PREFIX}{now}.jsonl"));
    fs::copy(path, &aside)?;
    fs::OpenOptions::new().append(true).open(&aside)?.sync_all()?;
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            let ours = entry.file_name().to_string_lossy().starts_with(ASIDE_PREFIX);
            // By its name, not its file time: a copy keeps the source's.
            let made = entry
                .file_name()
                .to_string_lossy()
                .trim_start_matches(ASIDE_PREFIX)
                .trim_end_matches(".jsonl")
                .parse::<i64>()
                .ok();
            let old = made.is_some_and(|made| {
                SystemTime::UNIX_EPOCH + Duration::from_millis(made.max(0) as u64)
                    < SystemTime::now() - KEPT_ASIDE
            });
            if ours && old {
                // One that will not go is tried again next time.
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(aside)
}
