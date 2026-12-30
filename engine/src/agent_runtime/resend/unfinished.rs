//! A "send again" whose new reply has shown nothing yet counts as not done:
//! the old chat comes back, after an error or Stop, and after a kill at the
//! next load. A small mark beside the chat says there is one.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ChatStamp;
use crate::agent_runtime::error::RuntimeError;
use crate::agent_runtime::session::Session;
use crate::agent_runtime::session_store::SessionStore;
use crate::agent_runtime::types::{ContentBlock, ConversationMessage, MessageRole};

const MARK: &str = "conversation.resend-unfinished.json";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    /// The file holding the chat as it was, beside this one.
    aside: String,
    /// The chat as the resend wrote it.
    written: ChatStamp,
}

fn beside(chat: &Path, name: &str) -> PathBuf {
    chat.parent().unwrap_or_else(|| Path::new(".")).join(name)
}

pub(super) fn mark(chat: &Path, aside: &Path, written: &ChatStamp) -> Result<(), RuntimeError> {
    let aside = aside.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let text = serde_json::to_string(&Mark { aside, written: written.clone() })?;
    let draft = beside(chat, &format!("{MARK}.new"));
    fs::write(&draft, text)?;
    fs::rename(draft, beside(chat, MARK))?;
    Ok(())
}

pub(super) fn clear(chat: &Path) {
    let mark = beside(chat, MARK);
    if let Err(error) = fs::remove_file(&mark) {
        if error.kind() != std::io::ErrorKind::NotFound {
            crate::logging::log_warn(
                "agent_runtime.resend",
                &format!("could not remove {} ({error})", mark.display()),
            );
        }
    }
}

/// Whether anything a person can see was saved after the message sent again:
/// words, a tool call or a picture from the model.
pub(super) fn shows_a_reply(messages: &[ConversationMessage], from_user_message: usize) -> bool {
    let mut users = 0;
    let start = messages.iter().position(|message| {
        let is_user = matches!(message.role, MessageRole::User);
        users += usize::from(is_user);
        is_user && users == from_user_message + 1
    });
    let Some(start) = start else { return false };
    messages[start + 1..].iter().filter(|m| matches!(m.role, MessageRole::Assistant)).any(|message| {
        message.blocks.iter().any(|block| match block {
            ContentBlock::Text { text } => !text.trim().is_empty(),
            ContentBlock::ToolUse { .. } | ContentBlock::Image { .. } => true,
            _ => false,
        })
    })
}

/// Put the kept chat in place of `chat`, when `untouched`. The mark goes either
/// way; a chat left as it is has its old copy named in the log. Returns the
/// messages now on disk when they were put back.
pub(super) fn put_back(chat: &Path, untouched: bool) -> Result<Option<Vec<ConversationMessage>>, RuntimeError> {
    let Ok(text) = fs::read_to_string(beside(chat, MARK)) else { return Ok(None) };
    let mark: Mark = serde_json::from_str(&text)?;
    let aside = beside(chat, &mark.aside);
    if !untouched {
        crate::logging::log_warn(
            "agent_runtime.resend",
            &format!(
                "a chat sent again was changed before its reply showed anything; it is left as it is, \
                 and the chat as it was is in {}",
                aside.display()
            ),
        );
        clear(chat);
        return Ok(None);
    }
    let old = Session::load_from_path("restore", &aside)?.messages;
    let draft = chat.with_extension("jsonl.tmp");
    fs::copy(&aside, &draft)?;
    fs::OpenOptions::new().append(true).open(&draft)?.sync_all()?;
    fs::rename(&draft, chat)?;
    clear(chat);
    Ok(Some(old))
}

/// Before a chat is shown or used: finish what a killed Aurora left. Says
/// whether the old chat was put back. Nothing is done while anyone holds the
/// chat.
pub fn recover(store: &SessionStore, thread_id: &str) -> Result<bool, RuntimeError> {
    let chat = store.session_path(thread_id);
    let Ok(text) = fs::read_to_string(beside(&chat, MARK)) else { return Ok(false) };
    let Ok(_lock) = crate::agent_runtime::host::run_lock::RunLock::acquire(store, thread_id) else {
        return Ok(false);
    };
    let mark: Mark = serde_json::from_str(&text)?;
    let untouched = ChatStamp::of(&chat)? == mark.written;
    Ok(put_back(&chat, untouched)?.is_some())
}
