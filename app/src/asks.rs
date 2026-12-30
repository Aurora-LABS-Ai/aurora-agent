//! `/compact` and `/suggest` (`engine/src/asks.rs` does them).

use chrono::Utc;
use gpui_kit::Context;

use crate::{pick::to_send, shell::Shell};

impl Shell {
    /// The open chat, the engine and the model, when a model may be asked.
    fn askable(&mut self, cx: &mut Context<Self>) -> Option<(String, String)> {
        let chat = self.selected.clone()?;
        if self.running.contains_key(&chat) || self.sending {
            self.fail("Wait for the reply to end first.".into(), cx);
            return None;
        }
        if let Some(why) = self.why_not_send(cx) {
            self.fail(why.into(), cx);
            return None;
        }
        let model = to_send(self.composer.read(cx).model(cx))?;
        if let Some(link) = self.engine.link() {
            link.set_turn_values(&chat, self.composer.read(cx).turn_values(cx));
        }
        Some((chat, model))
    }

    pub fn ask_compact(&mut self, cx: &mut Context<Self>) {
        let (Some(link), Some((chat, model))) = (self.engine.link(), self.askable(cx)) else {
            return;
        };
        let root = self.project_root().unwrap_or_default();
        let shown = self.shown.clone();
        // Held as "sending": no message goes into a chat being summarised.
        self.sending = true;
        self.sync_composer(cx);
        self.fail_for(Some(chat.clone()), "Summarising the earlier messages…".into(), cx);
        cx.spawn(async move |this, cx| {
            let done = link.compact(&root, &chat, &model, shown).await;
            let now = link.open_chat(&root, &chat).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                if this.selected.as_ref() == Some(&chat) {
                    if let Ok(transcript) = now {
                        this.show(transcript, cx);
                    }
                }
                match done {
                    Ok(Some(_)) => this.error = None,
                    Ok(None) => this.fail_for(Some(chat), "Nothing to summarise yet.".into(), cx),
                    Err(error) => {
                        this.fail_for(Some(chat), format!("Not summarised. {error:#}"), cx)
                    }
                }
                this.sync_composer(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ask_suggest(&mut self, cx: &mut Context<Self>) {
        let (Some(link), Some((chat, model))) = (self.engine.link(), self.askable(cx)) else {
            return;
        };
        self.composer
            .update(cx, |composer, cx| composer.suggestions_writing(&chat, cx));
        let run = format!("native-{}", Utc::now().timestamp_millis());
        cx.spawn(async move |this, cx| {
            let replies = link.suggest(&chat, &model, &run).await;
            let _ = this.update(cx, |this, cx| {
                let (replies, failed) = match replies {
                    Ok(replies) => (replies, None),
                    Err(error) => (Vec::new(), Some(error)),
                };
                this.composer
                    .update(cx, |composer, cx| composer.set_suggestions(&chat, replies, cx));
                if let Some(error) = failed {
                    this.fail_for(Some(chat), format!("No suggestions. {error:#}"), cx);
                }
            });
        })
        .detach();
    }
}
