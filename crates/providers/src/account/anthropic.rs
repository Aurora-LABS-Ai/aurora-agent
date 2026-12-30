//! The Anthropic account behind the API key (`AnthropicAccountCard.tsx`). No
//! API key can read the credit left, so a Console session is pasted once; the
//! engine reads the figures with it and never shows it again.

use std::sync::Arc;

use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::{DateTime, Utc};
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};

use super::parts;
use super::view::{ago, Meter, Tile};
use crate::parts as page_parts;

const BILLING: &str = "https://platform.claude.com/settings/billing";

/// The provider type this card belongs to.
pub const TYPE: &str = "anthropic-api";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Status {
    connected: bool,
    saved_at: Option<String>,
    key_hint: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Grant {
    name: String,
    granted_cents: i64,
    expires_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AutoReload {
    enabled: bool,
    threshold_cents: i64,
    target_cents: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Account {
    org_name: String,
    currency: String,
    balance_cents: i64,
    purchased_cents: i64,
    grants: Vec<Grant>,
    spend_cap_cents: Option<i64>,
    month_spend_cents: Option<i64>,
    month_resets_at: Option<String>,
    auto_reload: Option<AutoReload>,
    cache_status: Option<String>,
    cache_warning: bool,
    fetched_at_ms: i64,
}

enum Phase {
    Loading,
    /// Look-only window: the Console is not asked.
    NotRead,
    /// No session saved.
    Idle,
    /// The saved one stopped working.
    Ended,
    Ready(Box<Account>),
    Failed(String),
}

fn money(cents: i64, currency: &str) -> String {
    let value = format!("{:.2}", cents as f64 / 100.0);
    match currency {
        "" | "USD" => format!("${value}"),
        other => format!("{value} {other}"),
    }
}

/// `25 Dec`.
fn day(iso: &str) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(iso).ok()?;
    Some(
        at.with_timezone(&chrono::Local)
            .format("%-d %b")
            .to_string(),
    )
}

/// What the figures say, as words and a bar.
#[derive(Debug, PartialEq)]
struct Credit {
    left: String,
    of: String,
    used: Option<f32>,
    caption: Option<String>,
    out: bool,
}

fn credit(a: &Account) -> Credit {
    // What is left of everything granted plus bought.
    let total = a.grants.iter().map(|g| g.granted_cents).sum::<i64>() + a.purchased_cents;
    let used =
        (total > 0).then(|| ((total - a.balance_cents) as f32 / total as f32).clamp(0.0, 1.0));
    let caption = a
        .grants
        .iter()
        .filter(|g| g.expires_at.is_some())
        .min_by_key(|g| g.expires_at.clone())
        .map(|g| match g.expires_at.as_deref().and_then(day) {
            Some(day) => format!("{} · ends {day}", g.name),
            None => g.name.clone(),
        });
    Credit {
        left: money(a.balance_cents, &a.currency),
        of: if total > 0 {
            format!("left of {}", money(total, &a.currency))
        } else {
            "credit left".into()
        },
        used,
        caption,
        out: a.balance_cents <= 0,
    }
}

fn tiles(a: &Account) -> Vec<Tile> {
    let cap = a.spend_cap_cents.map_or_else(
        || "no cap reported".to_string(),
        |cap| {
            let cap = money(cap, &a.currency).replace(".00", "");
            match a.month_resets_at.as_deref().and_then(day) {
                Some(reset) => format!("of {cap} cap · resets {reset}"),
                None => format!("of {cap} cap"),
            }
        },
    );
    let reload = a.auto_reload.as_ref();
    vec![
        Tile {
            label: "This month".into(),
            value: money(a.month_spend_cents.unwrap_or(0), &a.currency),
            sub: cap,
        },
        Tile {
            label: "Auto top-up".into(),
            value: if reload.is_some_and(|r| r.enabled) {
                "On"
            } else {
                "Off"
            }
            .into(),
            sub: reload.map_or_else(
                || "not reported".to_string(),
                |r| {
                    format!(
                        "adds {} below {}",
                        money(r.target_cents, ""),
                        money(r.threshold_cents, "")
                    )
                },
            ),
        },
        Tile {
            label: "Prompt cache".into(),
            value: if a.cache_warning {
                "Check"
            } else if a.cache_status.as_deref() == Some("ok") {
                "OK"
            } else {
                "—"
            }
            .into(),
            sub: if a.cache_warning {
                "Anthropic flags a problem"
            } else {
                "no warning from Anthropic"
            }
            .into(),
        },
    ]
}

pub struct AnthropicCard {
    models: Arc<Models>,
    provider_id: String,
    phase: Phase,
    status: Status,
    field: Entity<ui::InputState>,
    form_error: Option<String>,
    /// A session is being checked.
    busy: bool,
    replacing: bool,
    error: Option<String>,
    turn: u64,
    _typed: Subscription,
}

impl AnthropicCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        look_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("sk-ant-sid…")
                .masked(true)
        });
        let typed = cx.subscribe_in(&field, window, |card, _, event, window, cx| match event {
            ui::InputEvent::PressEnter { .. } => card.connect(window, cx),
            ui::InputEvent::Change => cx.notify(),
            _ => {}
        });
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut card = Self {
            models,
            provider_id,
            phase: Phase::Loading,
            status: Status::default(),
            field,
            form_error: None,
            busy: false,
            replacing: false,
            error: None,
            turn: 0,
            _typed: typed,
        };
        if look_only {
            card.phase = Phase::NotRead;
        } else {
            card.read(false, cx);
        }
        card
    }

    /// `force`: the refresh button.
    fn read(&mut self, force: bool, cx: &mut Context<Self>) {
        self.turn += 1;
        let turn = self.turn;
        if !matches!(self.phase, Phase::Ready(_)) {
            self.phase = Phase::Loading;
        }
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let status = host.call("anthropic_console_status", json!({})).await;
            let read = match &status {
                Ok(_) => {
                    host.call("anthropic_console_account", json!({ "force": force }))
                        .await
                }
                Err(error) => Err(error.clone()),
            };
            let _ = this.update(cx, |card, cx| {
                if card.turn != turn {
                    return;
                }
                card.status = status
                    .ok()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                card.phase = phase_of(read);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.field.read(cx).value().trim().to_string();
        if key.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        self.form_error = None;
        let host = self.models.host();
        cx.spawn_in(window, async move |this, cx| {
            let result = host
                .call("anthropic_console_connect", json!({ "sessionKey": key }))
                .await;
            let _ = this.update_in(cx, |card, window, cx| {
                card.busy = false;
                match result {
                    Ok(_) => {
                        card.replacing = false;
                        card.field
                            .update(cx, |field, cx| field.set_value("", window, cx));
                        card.phase = Phase::Loading;
                        card.read(true, cx);
                    }
                    Err(error) => card.form_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let result = host.call("anthropic_console_disconnect", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                match result {
                    Ok(_) => {
                        card.turn += 1;
                        card.status = Status::default();
                        card.phase = Phase::Idle;
                        card.error = None;
                    }
                    Err(error) => card.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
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

    fn form(&self, save: &'static str, cancel: bool, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let empty = self.field.read(cx).value().trim().is_empty();
        let mut row = div().flex().items_center().gap(space.s2).child(
            ui::button(
                "session-save",
                if self.busy { "Checking…" } else { save },
                ui::ButtonKind::Primary,
                cx,
            )
            .disabled(self.busy || empty)
            .on_click(cx.listener(|card, _, window, cx| card.connect(window, cx))),
        );
        if cancel {
            row = row.child(
                ui::button("session-cancel", "Cancel", ui::ButtonKind::Ghost, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(|card, _, window, cx| {
                        card.replacing = false;
                        card.form_error = None;
                        card.field
                            .update(cx, |field, cx| field.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }
        let mut out = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space.s2)
            .child(page_parts::hint(
                "Console session",
                theme::get(cx).color.text_muted,
                cx,
            ))
            .child(ui::password(&self.field).width(theme::COLUMN_WIDTH));
        if let Some(error) = self.form_error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        out.child(row)
    }
}

fn phase_of(read: Result<Value, String>) -> Phase {
    let answer = match read {
        Ok(answer) => answer,
        Err(error) => return Phase::Failed(error),
    };
    match answer["state"].as_str() {
        Some("ready") => match serde_json::from_value(answer["account"].clone()) {
            Ok(account) => Phase::Ready(Box::new(account)),
            Err(error) => Phase::Failed(format!("The account was not understood: {error}")),
        },
        Some("ended") => Phase::Ended,
        _ => Phase::Idle,
    }
}

impl Render for AnthropicCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return div();
        };
        if matches!(self.phase, Phase::NotRead) {
            return super::not_read_card("anthropic", "Anthropic", cx);
        }
        let now = Utc::now().timestamp_millis();
        let subtitle = match &self.phase {
            Phase::NotRead => String::new(),
            Phase::Loading => "Reading the account…".to_string(),
            Phase::Idle => "Add a Console session to see the credit left".into(),
            Phase::Ended => "The Console session has ended".into(),
            Phase::Failed(_) => "Could not read the account".into(),
            Phase::Ready(a) => {
                format!("{} · updated {} ago", a.org_name, ago(a.fetched_at_ms, now))
            }
        };
        let t = theme::get(cx);
        let (space, size, muted) = (t.space, t.control.md, t.color.text_muted);
        let mut badges: Vec<AnyElement> = Vec::new();
        if matches!(&self.phase, Phase::Ready(a) if a.balance_cents <= 0) {
            badges.push(ui::badge("Out of credit", ui::Tone::Warning, cx).into_any_element());
        }
        let mut actions: Vec<AnyElement> = Vec::new();
        if self.status.connected {
            actions.push(
                ui::icon_button(
                    "account-refresh",
                    ui::Name::Retry,
                    "Read the credit now",
                    size,
                    cx,
                )
                .on_click(cx.listener(|card, _, _, cx| card.read(true, cx)))
                .into_any_element(),
            );
        }
        actions.push(page_parts::web_button(
            "account-web",
            "Open Billing in the Claude Console",
            BILLING,
            cx,
        ));
        let this = cx.entity().downgrade();
        actions.push(
            ui::switch("account-enable", provider.enabled, "Enable Anthropic")
                .on_change(move |on, _, cx| {
                    let _ = this.update(cx, |card, cx| card.set_enabled(on, cx));
                })
                .into_any_element(),
        );
        let head = page_parts::card_head("anthropic", "Anthropic", subtitle, badges, actions, cx);
        let body = div().flex().flex_col().gap(space.s4).p(space.s4);
        let body = match &self.phase {
            Phase::NotRead => body,
            Phase::Loading => body.child(page_parts::muted("Reading the account…", cx)),
            Phase::Idle | Phase::Ended => {
                let ended = matches!(self.phase, Phase::Ended);
                let words = if ended {
                    "The saved session has ended. Paste the current one."
                } else {
                    "To see your credit, paste the sessionKey cookie from platform.claude.com (DevTools › Application › Cookies)."
                };
                let save = if ended {
                    "Save new session"
                } else {
                    "Save session"
                };
                body.child(page_parts::muted(words, cx))
                    .child(self.form(save, false, cx))
            }
            Phase::Failed(reason) => {
                let (box_, retry) = parts::failed(reason, ui::ButtonKind::Secondary, cx);
                body.child(
                    box_.child(retry.on_click(cx.listener(|card, _, _, cx| card.read(true, cx)))),
                )
            }
            Phase::Ready(account) => {
                let c = credit(account);
                let meta = match &c.caption {
                    Some(caption) => format!("{} · {caption}", c.of),
                    None => c.of.clone(),
                };
                let figures = tiles(account);
                let auto = account.auto_reload.as_ref().is_some_and(|r| r.enabled);
                let note = if c.out {
                    "No credit left. Requests are refused until you add some.".to_string()
                } else {
                    format!("When the credit runs out, requests stop{}.", if auto { " unless auto top-up adds more" } else { "" })
                };
                let saved = self
                    .status
                    .saved_at
                    .as_deref()
                    .and_then(day)
                    .map_or_else(String::new, |d| format!(" · saved {d}"));
                let hint = format!(
                    "Console session {}{saved}",
                    self.status.key_hint.as_deref().unwrap_or("")
                );
                let mut body = body
                    .child(parts::meter(
                        &Meter {
                            label: c.left.clone(),
                            used: c.used,
                            meta,
                        },
                        cx,
                    ))
                    .child(parts::tiles(&figures, cx))
                    .child(page_parts::muted(note, cx));
                body = if self.replacing {
                    body.child(self.form("Save new session", true, cx))
                } else {
                    body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space.s2)
                            .child(page_parts::hint(hint, muted, cx).flex_1())
                            .child(
                                ui::button("session-replace", "Replace", ui::ButtonKind::Ghost, cx)
                                    .on_click(cx.listener(|card, _, _, cx| {
                                        card.replacing = true;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui::button("session-forget", "Forget", ui::ButtonKind::Ghost, cx)
                                    .on_click(cx.listener(|_, _, window, cx| {
                                        let this = cx.entity().downgrade();
                                        ui::confirm(
                                            window,
                                            cx,
                                            ui::Confirm {
                                                title: "Forget session?".into(),
                                                message: "Aurora stops showing your credit. Your API key stays.".into(),
                                                action: "Forget".into(),
                                                destructive: true,
                                            },
                                            move |_, cx| {
                                                let _ = this.update(cx, |card, cx| card.forget(cx));
                                            },
                                        );
                                    })),
                            ),
                    )
                };
                body
            }
        };
        let mut out = div().flex().flex_col().gap(space.s2);
        if let Some(error) = self.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        out.child(ui::card(cx).child(head).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::{credit, phase_of, tiles, Account, Phase};
    use serde_json::json;

    fn account() -> Account {
        serde_json::from_value(json!({
            "orgName": "Made up", "currency": "USD", "balanceCents": 7810,
            "purchasedCents": 0, "spendCapCents": 50000, "monthSpendCents": 0,
            "grants": [{"name": "API credit (Max)", "grantedCents": 10000,
                        "expiresAt": "2026-12-25T12:00:00Z"}],
            "autoReload": {"enabled": false, "thresholdCents": 500, "targetCents": 2000},
            "cacheStatus": "ok"
        }))
        .unwrap()
    }

    #[test]
    fn the_credit_is_what_is_left_of_what_was_given() {
        let c = credit(&account());
        assert_eq!(c.left, "$78.10");
        assert_eq!(c.of, "left of $100.00");
        assert!((c.used.unwrap() - 0.219).abs() < 0.001);
        assert_eq!(c.caption.as_deref(), Some("API credit (Max) · ends 25 Dec"));
        assert!(!c.out);
    }

    #[test]
    fn the_tiles_read_like_todays() {
        let t = tiles(&account());
        assert_eq!(t[0].value, "$0.00");
        assert_eq!(t[0].sub, "of $500 cap");
        assert_eq!(
            (t[1].value.as_str(), t[1].sub.as_str()),
            ("Off", "adds $20.00 below $5.00")
        );
        assert_eq!(t[2].value, "OK");
    }

    #[test]
    fn a_session_that_ended_is_not_an_error() {
        assert!(matches!(
            phase_of(Ok(json!({"state": "ended"}))),
            Phase::Ended
        ));
        assert!(matches!(
            phase_of(Ok(json!({"state": "notConnected"}))),
            Phase::Idle
        ));
        assert!(matches!(phase_of(Err("down".into())), Phase::Failed(_)));
    }
}
