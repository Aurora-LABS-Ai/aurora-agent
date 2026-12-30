//! `/compact` and `/suggest`, behind the same model gate as a send.
//!
//! Compaction rewrites what the model reads next, so it is held to what Retry
//! is: refused while the chat runs or when the saved chat is not what is on
//! screen. The engine itself takes the chat's run lock, reads the file again if
//! another program wrote it, keeps every message (it adds a summary marker) and
//! replaces the file in one rename; `app/tests/retry_safety.rs` checks it.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use aurora_lib::native::{self, EngineTurn, HostEmitter, NATIVE_WINDOW_CLIENT};
use serde_json::json;

use crate::{gate, saved, EngineLink};

impl EngineLink {
    /// Summarise the chat's earlier messages now. `project_root` is empty for
    /// an Aurora Chat; `shown` is every item id on screen. `Ok(None)`: there
    /// was nothing to summarise.
    pub async fn compact(
        &self,
        project_root: &str,
        chat_id: &str,
        model: &str,
        shown: Vec<String>,
    ) -> Result<Option<(u32, u32)>> {
        let work = async {
            anyhow::ensure!(
                !self.inner.registry.is_turn_active(chat_id),
                "this chat is still running; stop it first"
            );
            let (registry, events) = (self.inner.registry.clone(), self.inner.events.clone());
            let id = chat_id.to_string();
            let saved_ids = self
                .on_engine(async move {
                    let state = native::thread_load(id, &registry, &events)
                        .await
                        .map_err(|e| anyhow!("Aurora could not read that chat: {e}"))?;
                    Ok(state.map_or_else(Vec::new, |state| {
                        saved::items(&state.messages)
                            .iter()
                            .map(|item| saved::item_id(item).to_string())
                            .collect::<Vec<_>>()
                    }))
                })
                .await?;
            anyhow::ensure!(crate::retry::all_shown(&saved_ids, &shown), crate::retry::CHANGED);
            let chat = project_root.is_empty();
            let mut turn = EngineTurn {
                thread_id: chat_id.to_string(),
                client: Some(NATIVE_WINDOW_CLIENT.to_string()),
                turn_id: Some(uuid::Uuid::new_v4().to_string()),
                workspace: (!chat).then(|| project_root.to_string()),
                model: Some(model.to_string()),
                values: self.turn_values(chat_id)?,
                ..Default::default()
            };
            if chat {
                turn.mode = serde_json::from_value(json!("chat")).ok();
            }
            let registry = self.inner.registry.clone();
            let emitter = Arc::new(HostEmitter::new(self.inner.events.clone()));
            self.on_engine(async move {
                native::engine_compact(registry, emitter, turn)
                    .await
                    .map_err(|e| anyhow!(e))
            })
            .await
        };
        gate::with_model(Arc::new(self.clone()), model, work).await
    }

    /// Quick replies to the chat's last answer. Sends one request.
    pub async fn suggest(&self, chat_id: &str, model: &str, run_id: &str) -> Result<Vec<String>> {
        let work = async {
            let registry = self.inner.registry.clone();
            let (chat, picked, run) = (chat_id.to_string(), model.to_string(), run_id.to_string());
            let values = self.turn_values(chat_id)?;
            self.on_engine(async move {
                native::engine_suggest_with(registry, chat, picked, run, values)
                    .await
                    .map_err(|e| anyhow!(e))
            })
            .await
        };
        gate::with_model(Arc::new(self.clone()), model, work).await
    }
}
