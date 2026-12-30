//! The account card at the top of a provider's Connection tab: one card for
//! every provider that reads its account with the key on its row. What differs
//! between them is in [`source`].

pub mod anthropic;
pub mod ark;
pub(crate) mod cursor_models;
pub mod modal;
mod modal_data;
mod modal_steps;
mod parts;
pub mod plans;
mod sign_in_page;
pub mod signin;
mod signin_gemini;
mod signin_list;
mod signin_news;
mod signin_resets;
#[cfg(test)]
mod signin_tests;
pub mod signin_view;
pub mod source;
pub mod view;

use std::sync::Arc;

use aurora_models::{Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::Value;

use self::source::Source;
use self::view::Tone;
use crate::parts as page_parts;

enum Read {
    NoKey,
    Reading,
    Loaded { answer: Value, at: i64 },
    Failed(String),
}

pub struct AccountCard {
    models: Arc<Models>,
    provider_id: String,
    source: Source,
    read: Read,
    /// The key and address the figures belong to; another of either is another
    /// account.
    asked: Option<(String, String)>,
    /// Which read is current, so a late answer is dropped.
    turn: u64,
    look_only: bool,
    error: Option<String>,
}

impl AccountCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        source: Source,
        look_only: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |card, cx| card.follow(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut card = Self {
            models,
            provider_id,
            source,
            read: Read::NoKey,
            asked: None,
            turn: 0,
            look_only,
            error: None,
        };
        card.follow(cx);
        card
    }

    fn provider(&self) -> Option<Provider> {
        self.models.read(|s| s.provider(&self.provider_id).cloned())
    }

    /// Reads again when the row's key or address is another one.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.look_only {
            return;
        }
        let Some(provider) = self.provider() else {
            return;
        };
        let row = (
            provider.api_key.trim().to_string(),
            provider.base_url.clone(),
        );
        if self.asked.as_ref() != Some(&row) {
            self.asked = Some(row);
            self.fetch(cx);
        }
        cx.notify();
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        let Some((key, base_url)) = self.asked.clone() else {
            return;
        };
        if key.is_empty() {
            self.read = Read::NoKey;
            cx.notify();
            return;
        }
        self.read = Read::Reading;
        let (command, args) = self.source.request(&key, &base_url);
        let host = self.models.host();
        let turn = self.turn;
        cx.spawn(async move |this, cx| {
            let result = host.call(command, args).await;
            // Ignored: the page was closed.
            let _ = this.update(cx, |card, cx| {
                if card.turn != turn {
                    return;
                }
                card.read = match result {
                    Ok(answer) => Read::Loaded {
                        answer,
                        at: chrono::Utc::now().timestamp_millis(),
                    },
                    Err(error) => Read::Failed(error),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.provider_id.clone();
        cx.spawn(async move |this, cx| {
            let result = models.edit_provider(&id, move |p| p.enabled = on).await;
            let _ = this.update(cx, |card, cx| {
                card.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AccountCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.provider() else {
            return div();
        };
        if self.look_only {
            return not_read_card(&provider.id, provider.display_name(), cx);
        }
        let words = self.source.words();
        let view = match &self.read {
            Read::Loaded { answer, at } => Some(self.source.view(answer, *at, chrono::Utc::now())),
            _ => None,
        };
        let subtitle = match (&self.read, &view) {
            (Read::NoKey, _) => words.no_key.to_string(),
            (Read::Reading, _) => words.reading.to_string(),
            (Read::Failed(_), _) => words.failed.to_string(),
            (Read::Loaded { .. }, view) => view
                .as_ref()
                .map(|v| v.subtitle.clone())
                .unwrap_or_default(),
        };
        let t = theme::get(cx);
        let (space, size, muted) = (t.space, t.control.md, t.color.text_muted);
        let name = provider.display_name().to_string();

        let mut badges: Vec<AnyElement> = Vec::new();
        if let Some(plan) = view.as_ref().and_then(|v| v.plan.clone()) {
            badges.push(ui::badge(plan, ui::Tone::Success, cx).into_any_element());
        }
        if let Some((text, tone)) = view.as_ref().and_then(|v| v.badge) {
            let tone = match tone {
                Tone::Neutral => ui::Tone::Neutral,
                Tone::Warning => ui::Tone::Warning,
            };
            badges.push(ui::badge(text, tone, cx).into_any_element());
        }
        let mut actions: Vec<AnyElement> = Vec::new();
        if !matches!(self.read, Read::NoKey) {
            actions.push(
                ui::icon_button("account-refresh", ui::Name::Retry, words.refresh, size, cx)
                    .disabled(matches!(self.read, Read::Reading))
                    .on_click(cx.listener(|card, _, _, cx| card.fetch(cx)))
                    .into_any_element(),
            );
        }
        actions.push(page_parts::web_button(
            "account-web",
            words.website,
            words.url,
            cx,
        ));
        let this = cx.entity().downgrade();
        actions.push(
            ui::switch("account-enable", provider.enabled, format!("Enable {name}"))
                .on_change(move |on, _, cx| {
                    let _ = this.update(cx, |card, cx| card.set_enabled(on, cx));
                })
                .into_any_element(),
        );
        let head = page_parts::card_head(&provider.id, &name, subtitle, badges, actions, cx);

        let mut body = div().flex().flex_col().gap(space.s4).p(space.s4);
        let mut empty = false;
        match (&self.read, view) {
            (Read::NoKey, _) => match words.hint {
                Some(hint) => body = body.child(page_parts::muted(hint, cx)),
                None => empty = true,
            },
            (Read::Reading, _) => body = body.child(page_parts::muted(words.reading, cx)),
            (Read::Failed(reason), _) => {
                let (box_, retry) = parts::failed(reason, ui::ButtonKind::Secondary, cx);
                body = body.child(
                    box_.child(retry.on_click(cx.listener(|card, _, _, cx| card.fetch(cx)))),
                );
            }
            (Read::Loaded { .. }, Some(view)) => {
                for meter in &view.meters {
                    body = body.child(parts::meter(meter, cx));
                }
                if !view.tiles.is_empty() {
                    body = body.child(parts::tiles(&view.tiles, cx));
                }
                for note in view.notes {
                    body = body.child(page_parts::muted(note, cx));
                }
                for line in view.footer {
                    body = body.child(page_parts::hint(line, muted, cx));
                }
            }
            (Read::Loaded { .. }, None) => empty = true,
        }
        let t = theme::get(cx);
        let mut card = ui::card(cx).child(head);
        if !empty {
            card = card.child(body);
        }
        let mut out = div().flex().flex_col().gap(t.space.s2);
        if let Some(error) = self.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        out.child(card)
    }
}

/// In a look-only window the accounts are not read: no request leaves, and no
/// button is offered that could not work.
pub(crate) const NOT_READ: &str = "The account is not read in this window yet.";

pub(crate) fn not_read_card(id: &str, name: &str, cx: &App) -> Div {
    let head = page_parts::card_head(id, name, NOT_READ, Vec::new(), Vec::new(), cx).border_b_0();
    ui::card(cx).child(head)
}
