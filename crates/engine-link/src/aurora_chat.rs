//! Aurora Chat: the chats in `Chats\`, which belong to no project, and the
//! turns sent in them. Opening, stopping, queueing, rename, pin, archive and
//! delete need nothing of their own: the engine finds a chat by its id.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use aurora_chat_model::ChatSummary;
use aurora_lib::native;

use crate::{gate, Attachments, EngineLink};

impl EngineLink {
    /// Aurora Chat's chats: pinned first, then newest first. Archived ones and
    /// ones never written to are left out, as in the project lists.
    pub async fn aurora_chats(&self) -> Result<Vec<ChatSummary>> {
        let registry = self.inner.registry.clone();
        let chats = self
            .on_engine(async move {
                native::thread_list_summaries(None, Some("chat".to_string()), &registry)
                    .await
                    .map_err(|e| anyhow!(e))
            })
            .await?;
        Ok(crate::listed(chats))
    }

    /// An id for a new Aurora Chat chat. The first message writes it.
    pub fn new_aurora_chat(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// [`EngineLink::send_with`] for Aurora Chat: its own tools, no project.
    pub async fn send_aurora(
        &self,
        chat_id: &str,
        text: &str,
        model: &str,
        attached: Attachments,
    ) -> Result<String> {
        let turn = self.start_turn(None, chat_id, text, model, attached, None);
        let started = gate::with_model(Arc::new(self.clone()), model, turn).await?;
        Ok(started.0)
    }
}
