//! A chat row's "Model ›" (`LeftRail.tsx`): the chat's own model first, then
//! the most used, at most five more; anything else is picked in the composer.

use chrono::Utc;
use gpui_kit::Context;

use crate::shell::Shell;

/// How many of the most used models are offered.
const MENU_MODELS: usize = 5;

#[derive(Debug, PartialEq)]
pub struct ModelRow {
    pub selection: String,
    pub label: String,
    pub provider: String,
    /// Whose logo it wears.
    pub provider_id: String,
    pub current: bool,
}

impl Shell {
    pub fn menu_models(&self, chat: &str) -> Vec<ModelRow> {
        let Some(models) = &self.models else {
            return Vec::new();
        };
        let current = self.chat_models.get(chat).cloned().unwrap_or_default();
        models.read(|state| {
            let rows = state.picker_models(false);
            let mut wanted = vec![current.clone()];
            let most = state.most_used(&rows, &current, Utc::now().timestamp_millis(), MENU_MODELS);
            if most.is_empty() {
                // A fresh install has no history: the first few, not nothing.
                wanted.extend(
                    rows.iter()
                        .map(|row| row.selection())
                        .filter(|pick| *pick != current)
                        .take(MENU_MODELS),
                );
            } else {
                wanted.extend(most);
            }
            wanted
                .iter()
                .filter_map(|pick| rows.iter().find(|row| row.selection() == *pick))
                .map(|row| ModelRow {
                    selection: row.selection(),
                    label: row.label.clone(),
                    provider: row.provider_name.clone(),
                    provider_id: row.provider_id.clone(),
                    current: row.selection() == current,
                })
                .collect()
        })
    }

    /// Give a chat this model: saved on the chat, and on the button when the
    /// chat is the open one.
    pub fn set_model_of(&mut self, chat: String, selection: String, cx: &mut Context<Self>) {
        let Some(models) = self.models.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let saved = models.set_chat_model(&chat, &selection).await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    this.chat_models.insert(chat.clone(), selection.clone());
                    if this.selected.as_ref() == Some(&chat) {
                        let plan = this.pick.show(None).1;
                        this.pick.read(Some(selection), plan);
                        this.show_pick(cx);
                        this.stop_if_model_switched(cx);
                    }
                    cx.notify();
                }
                Err(error) => this.fail(format!("The model was not changed. {error}"), cx),
            });
        })
        .detach();
    }
}
