//! Codex: spending a saved-up reset of the usage windows, after asking.

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::Utc;
use gpui_kit::*;
use serde_json::{json, Value};

use super::signin::SignInCard;
use super::signin_view as view;
use crate::parts as page_parts;

impl SignInCard {
    /// Codex: resets of the usage windows the account has saved up.
    pub(super) fn resets(&self, account: String, available: u64, cx: &mut Context<Self>) -> Div {
        let space = theme::get(cx).space;
        // Nothing to give back: a reset spent now would be wasted.
        let unused = match &self.usage {
            Some(Ok(usage)) => ["primary", "secondary"]
                .iter()
                .filter_map(|key| usage[*key]["usedPercent"].as_f64())
                .reduce(f64::max)
                .is_some_and(|most| most <= 0.0),
            _ => false,
        };
        let words = if unused {
            format!("Usage resets: {available} available · nothing to reset at 0% used")
        } else {
            format!("Usage resets: {available} available")
        };
        // One was sent and not answered for: it is tried again as the same
        // request, or put away, before another can be spent.
        let unanswered = self.reset_retry.is_some();
        let mut out = div().flex().flex_col().items_start().gap(space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(space.s3)
                .child(page_parts::muted(words, cx))
                .children((!unused && !unanswered).then(|| {
                    ui::button("use-reset", "Use a reset", ui::ButtonKind::Secondary, cx)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |card, _, window, cx| {
                            card.offer_reset(account.clone(), window, cx)
                        }))
                })),
        );
        if let Some(said) = self.reset_said.clone() {
            out = out.child(page_parts::muted(said, cx));
        }
        if unanswered {
            out = out.child(
                div()
                    .flex()
                    .gap(space.s2)
                    .child(
                        ui::button("reset-again", "Try again", ui::ButtonKind::Secondary, cx)
                            .disabled(self.busy)
                            .on_click(cx.listener(|card, _, _, cx| card.retry_reset(cx))),
                    )
                    .child(
                        ui::button("reset-close", "Close", ui::ButtonKind::Ghost, cx)
                            .disabled(self.busy)
                            .on_click(cx.listener(|card, _, _, cx| {
                                card.reset_retry = None;
                                card.error = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        out
    }

    /// Looks up the reset, then asks before spending it.
    pub(super) fn offer_reset(&mut self, account: String, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.busy = true;
        self.reset_said = Some("Checking your resets…".into());
        cx.spawn_in(window, async move |this, cx| {
            let list = host
                .call("codex_resets_list", json!({ "accountId": account }))
                .await;
            let _ = this.update_in(cx, |card, window, cx| {
                card.busy = false;
                card.reset_said = None;
                cx.notify();
                let credit = match list {
                    Ok(list) => view::first_reset(&list),
                    Err(e) => {
                        card.error = Some(e);
                        return;
                    }
                };
                let Some((credit, title)) = credit else {
                    card.reset_said = Some("No reset can be used on this plan.".into());
                    return;
                };
                // Names this attempt, so a repeat spends nothing twice.
                let request = format!("aurora-{}", Utc::now().timestamp_micros());
                let this = cx.entity().downgrade();
                ui::confirm(
                    window,
                    cx,
                    ui::Confirm {
                        title: format!("Use “{title}”?").into(),
                        message: "Your usage limits are reset now and the reset is spent.".into(),
                        action: "Reset limits now".into(),
                        destructive: false,
                    },
                    move |_, cx| {
                        let args = json!({
                            "accountId": account, "creditId": credit, "requestId": request
                        });
                        let _ = this.update(cx, |card, cx| card.spend_reset(args, cx));
                    },
                );
            });
        })
        .detach();
        cx.notify();
    }

    /// The same request again, under the same name, so it is spent only once.
    pub(super) fn retry_reset(&mut self, cx: &mut Context<Self>) {
        if let Some(args) = self.reset_retry.clone() {
            self.spend_reset(args, cx);
        }
    }

    pub(super) fn spend_reset(&mut self, args: Value, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.busy = true;
        self.error = None;
        self.reset_said = Some("Resetting limits…".into());
        cx.spawn(async move |this, cx| {
            let result = host.call("codex_reset_use", args.clone()).await;
            let _ = this.update(cx, |card, cx| {
                card.busy = false;
                match result {
                    Ok(outcome) => {
                        card.reset_retry = None;
                        card.reset_said = outcome["message"].as_str().map(str::to_string);
                        card.read(true, cx);
                    }
                    Err(e) => {
                        card.reset_said = None;
                        card.reset_retry = Some(args);
                        card.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
