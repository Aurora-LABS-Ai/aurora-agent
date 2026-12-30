//! Antigravity: the account's notices, and rows of the list it dropped.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::signin::SignInCard;
use super::signin_view as view;
use crate::parts as page_parts;

impl SignInCard {
    /// Antigravity: what the account's own list says, and rows it dropped.
    pub(super) fn model_news(&self, cx: &mut Context<Self>) -> Div {
        let space = theme::get(cx).space;
        let saved: Vec<(String, String)> = self.models.read(|s| {
            s.models_of(&self.provider_id)
                .into_iter()
                .map(|m| (m.model_key.clone(), m.display_label()))
                .collect()
        });
        let old = view::not_offered(&self.catalogue, &saved);
        let mut out = div().flex().flex_col().items_start().gap(space.s2);
        for notice in view::notices(&self.catalogue) {
            out = out.child(page_parts::muted(notice, cx));
        }
        if !old.is_empty() {
            let names: Vec<&str> = old.iter().take(3).map(|m| m.1.as_str()).collect();
            let more = old.len().saturating_sub(3);
            let names = if more > 0 {
                format!("{} and {more} more", names.join(", "))
            } else {
                names.join(", ")
            };
            let words = if old.len() == 1 {
                format!("This account no longer has {names}. Chats on it fail.")
            } else {
                format!("This account no longer has {} of your models ({names}). Chats on them fail.", old.len())
            };
            let label = if old.len() == 1 {
                "Remove it".to_string()
            } else {
                format!("Remove {}", old.len())
            };
            let ids: Vec<String> = old
                .iter()
                .map(|m| format!("{}::{}", self.provider_id, m.0))
                .collect();
            out = out.child(page_parts::muted(words, cx)).child(
                ui::button("remove-old", label, ui::ButtonKind::Secondary, cx).on_click(
                    cx.listener(move |_, _, window, cx| {
                        let this = cx.entity().downgrade();
                        let ids = ids.clone();
                        ui::confirm(
                            window,
                            cx,
                            ui::Confirm {
                                title: "Remove these models from your list?".into(),
                                message: "Their settings are deleted. Your chats stay.".into(),
                                action: "Remove".into(),
                                destructive: true,
                            },
                            move |_, cx| {
                                let ids = ids.clone();
                                let _ = this.update(cx, |card, cx| card.remove_models(ids, cx));
                            },
                        );
                    }),
                ),
            );
        }
        out
    }

    fn remove_models(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let mut failed = None;
            for id in ids {
                if let Err(e) = models.delete_model(&id).await {
                    failed = Some(e);
                    break;
                }
            }
            let _ = this.update(cx, |card, cx| {
                card.error = failed;
                cx.notify();
            });
        })
        .detach();
    }
}
