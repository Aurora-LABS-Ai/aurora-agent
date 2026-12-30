//! "Retry" (and, later, editing a sent message): send a message again in place
//! of it and all that followed. The engine does it in one step
//! (`engine_resend`): the saved chat is never cut first. This end only holds
//! what is on screen against the saved chat, and shows the turn once the engine
//! has replaced it. A refusal leaves every file as it was.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use aurora_lib::native::{self, HostEmitter};

use crate::{gate, pictures, saved, sink, Attachments, EngineLink};

/// Sent to the window when a turn that replaced the chat then failed, and the
/// chat may be the earlier one again: `{chatId, error}`.
pub const RETRY_UNDONE: &str = "native_retry_undone";

/// Whether this program offers Retry. No program may be handed over with it on
/// unless `app/tests/retry_safety.rs` and `engine_turns.rs` pass on its sources.
pub fn retry_offered() -> bool {
    true
}

impl EngineLink {
    /// Send `text` again in place of the person's message `item_id`.
    /// `project_root` is empty for an Aurora Chat. `shown` is every item id
    /// the window has on screen: if the saved chat holds anything else
    /// (another program wrote to it), nothing changes. Returns once the chat
    /// is replaced and the turn is under way.
    #[allow(clippy::too_many_arguments)]
    pub async fn retry(
        &self,
        project_root: &str,
        chat_id: &str,
        item_id: &str,
        text: &str,
        model: &str,
        pictures: Vec<Vec<u8>>,
        shown: Vec<String>,
    ) -> Result<String> {
        anyhow::ensure!(retry_offered(), "Retry is switched off in this program");
        let target = Target {
            chat_id,
            item_id,
            text,
            shown,
        };
        let work = self.send_again(project_root, target, model, pictures);
        gate::with_model(Arc::new(self.clone()), model, work).await
    }

    async fn send_again(
        &self,
        project_root: &str,
        target: Target<'_>,
        model: &str,
        pictures: Vec<Vec<u8>>,
    ) -> Result<String> {
        let (chat_id, text) = (target.chat_id, target.text);
        anyhow::ensure!(
            !self.inner.registry.is_turn_active(chat_id),
            "this chat is still running; stop it first"
        );
        // Read from disk, not from what this program has in memory.
        self.inner.registry.forget_thread_runtime(chat_id);
        let seen = self
            .inner
            .stamps
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(chat_id)
            .cloned()
            .context(CHANGED)?;
        // Reading a chat drops a line that was cut off, which may be another
        // program's message still being written.
        let folder = self.chat_folder(chat_id).await?;
        let saved_now = std::fs::read_to_string(folder.join("conversation.jsonl"))
            .context("the chat could not be read")?;
        anyhow::ensure!(
            saved_now
                .lines()
                .all(|line| line.trim().is_empty()
                    || serde_json::from_str::<serde_json::Value>(line).is_ok()),
            "the saved chat has a line that cannot be read, so nothing was changed"
        );
        let ordinal = self.message_to_replace(&target).await?;
        self.inner.registry.forget_thread_runtime(chat_id);

        let runtime = self.inner.runtime.as_ref().context("the engine has stopped")?;
        let root = Some(project_root).filter(|root| !root.is_empty());
        let attached = Attachments {
            pictures,
            ..Attachments::default()
        };
        let (turn_id, turn, pictures) =
            self.prepare_turn(root, chat_id, text, model, attached).await?;
        let asked_at = chrono::Utc::now().timestamp_millis();
        let raw = self.inner.raw.clone();
        let stopped = || anyhow!("the engine has stopped");
        // Its events wait until the chat is known to be the new one: a
        // refusal must not leave a turn on screen.
        raw.send(sink::Raw::Hold {
            turn_id: turn_id.clone(),
        })
        .map_err(|_| stopped())?;
        let begin = sink::Raw::Begin {
            turn_id: turn_id.clone(),
            chat_id: chat_id.to_string(),
            text: text.to_string(),
            pictures,
            number: u32::try_from(ordinal).unwrap_or(u32::MAX),
            report: None,
            agent: None,
        };

        let registry = self.inner.registry.clone();
        let emitter = Arc::new(HostEmitter::new(self.inner.events.clone()));
        let (link, chat, then) = (self.clone(), chat_id.to_string(), seen.clone());
        let id = turn_id.clone();
        let task = runtime.spawn(async move {
            let run = tokio::spawn(native::engine_resend(registry, emitter, turn, ordinal, then));
            let outcome = run
                .await
                .unwrap_or_else(|panic| Err(format!("the turn stopped unexpectedly: {panic}")));
            link.stamp(&chat).await;
            outcome
        });

        // Until the saved chat is replaced, or the engine refuses.
        loop {
            if task.is_finished() {
                break;
            }
            if self.replaced(chat_id, text, asked_at).await {
                raw.send(sink::Raw::Release(Box::new(begin))).map_err(|_| stopped())?;
                // A turn that then fails says so itself; one that ends with
                // an error and no event is told to the window here. The
                // engine may also have put the earlier answer back, which the
                // window learns by reading the chat again.
                let (raw, id) = (raw.clone(), id.clone());
                let (listeners, chat) = (self.inner.listeners.clone(), chat_id.to_string());
                runtime.spawn(async move {
                    if let Ok(Err(error)) = task.await {
                        let error = plain(&error).to_string();
                        let payload = serde_json::json!({ "turnId": id, "error": error });
                        let _ = raw.send(sink::Raw::Event {
                            channel: "agent_turn_error".into(),
                            payload,
                        });
                        let told = serde_json::json!({ "chatId": chat, "error": error });
                        listeners.send(RETRY_UNDONE, &told);
                    }
                });
                return Ok(turn_id);
            }
            self.on_engine(async {
                tokio::time::sleep(Duration::from_millis(30)).await;
                Ok(())
            })
            .await?;
        }
        let outcome = self
            .on_engine(async move { task.await.map_err(|e| anyhow!("the turn was lost: {e}")) })
            .await?;
        // It may have replaced the chat and ended between two looks.
        if self.replaced(chat_id, text, asked_at).await {
            raw.send(sink::Raw::Release(Box::new(begin))).map_err(|_| stopped())?;
            return Ok(turn_id);
        }
        raw.send(sink::Raw::Drop {
            turn_id: turn_id.clone(),
        })
        .map_err(|_| stopped())?;
        self.inner.registry.forget_thread_runtime(chat_id);
        match outcome {
            Err(error) => Err(anyhow!(plain(&error).to_string())),
            Ok(()) => Err(anyhow!("the message was not sent, so the chat is as it was")),
        }
    }

    /// Whether the saved chat holds the message just sent again, made at or
    /// after `asked_at`. Read from the file: the engine's stamp would wait for
    /// the turn to end. A chat another program changed, which the engine then
    /// refuses, holds no such message.
    async fn replaced(&self, chat_id: &str, text: &str, asked_at: i64) -> bool {
        let Ok(folder) = self.chat_folder(chat_id).await else {
            return false;
        };
        std::fs::read_to_string(folder.join("conversation.jsonl"))
            .is_ok_and(|chat| chat.lines().rev().any(|line| says(line, text, asked_at)))
    }

    async fn chat_folder(&self, chat_id: &str) -> Result<std::path::PathBuf> {
        use aurora_host::Host as _;
        let folder = self
            .call("thread_folder", serde_json::json!({ "threadId": chat_id }))
            .await
            .map_err(|error| anyhow!(error))?;
        folder
            .as_str()
            .map(std::path::PathBuf::from)
            .context("this chat has no folder yet")
    }

    /// Which saved message the item is, or why it cannot be replaced.
    async fn message_to_replace(&self, target: &Target<'_>) -> Result<usize> {
        let (registry, events) = (self.inner.registry.clone(), self.inner.events.clone());
        let (id, item, words) = (
            target.chat_id.to_string(),
            target.item_id.to_string(),
            target.text.to_string(),
        );
        let shown = target.shown.clone();
        self.on_engine(async move {
            let state = native::thread_load(id, &registry, &events)
                .await
                .map_err(|e| anyhow!("Aurora could not read that chat: {e}"))?
                .context("that chat is no longer on disk")?;
            // Sending again would drop turns this window never showed.
            let saved_ids: Vec<String> = saved::items(&state.messages)
                .iter()
                .map(|item| saved::item_id(item).to_string())
                .collect();
            // What was on screen but never saved (the half answer of a stopped
            // reply) is nothing that could be lost.
            anyhow::ensure!(all_shown(&saved_ids, &shown), CHANGED);
            let ordinal = saved::user_ordinal(&state.messages, &item, &words)
                .context("that message was not found among the saved ones")?;
            let asked = state
                .messages
                .iter()
                .filter(|m| saved::starts_turn(m))
                .nth(ordinal);
            // Sending it again would go without them.
            anyhow::ensure!(
                asked.is_some_and(|m| m.attached_prompt_chips.is_none()
                    && m.attached_selected_elements.is_none()),
                "that message had attachments a retry would drop; send it again by hand"
            );
            Ok(ordinal)
        })
        .await
    }
}

/// Whether every saved item was on the window's screen.
pub(crate) fn all_shown(saved: &[String], shown: &[String]) -> bool {
    let shown: std::collections::HashSet<&String> = shown.iter().collect();
    saved.iter().all(|id| shown.contains(id))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_saved_item_never_shown_stands_in_the_way() {
        let ids = |of: &[&str]| of.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let saved = ids(&["t0-user", "t0-1"]);
        // A stopped reply's half answer is on screen and not saved.
        assert!(super::all_shown(&saved, &ids(&["t0-user", "t0-1", "t0-2"])));
        assert!(!super::all_shown(&saved, &ids(&["t0-user"])));
    }
}

/// The engine's reason without its own label for the kind of error.
fn plain(error: &str) -> &str {
    error.strip_prefix("invalid state: ").unwrap_or(error)
}

/// Whether a saved line is a message of the person's saying `text`, made at or
/// after `since` (milliseconds).
fn says(line: &str, text: &str, since: i64) -> bool {
    serde_json::from_str::<serde_json::Value>(line).is_ok_and(|line| {
        let said: String = line["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect();
        line["role"] == "user"
            && line["timestamp"].as_i64().is_some_and(|made| made >= since)
            && pictures::split(&said).0.trim() == text.trim()
    })
}

/// The message to replace, as the window showed it.
struct Target<'a> {
    chat_id: &'a str,
    item_id: &'a str,
    text: &'a str,
    shown: Vec<String>,
}

pub(crate) const CHANGED: &str =
    "this chat was changed by another Aurora since it was shown; it has been read again";
