//! OpenCode Go and Command Code: what is left of the plan, and adding its
//! models to the list (`OpenCodeProviderCard`, `CommandCodeProviderCard`).

use std::sync::Arc;

use aurora_models::{Model, Models};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::{DateTime, Utc};
use gpui_kit::*;
use serde_json::{json, Value};

use super::parts;
use super::sign_in_page;
use super::view::{duration, Meter};
use crate::parts as page_parts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    OpenCode,
    CommandCode,
}

impl Plan {
    pub fn of(provider_id: &str) -> Option<Self> {
        match provider_id {
            "opencode-go" => Some(Self::OpenCode),
            "commandcode" => Some(Self::CommandCode),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode Go",
            Self::CommandCode => "Command Code",
        }
    }

    fn website(self) -> (&'static str, &'static str) {
        match self {
            Self::OpenCode => ("Open your OpenCode key page", "https://opencode.ai/auth"),
            Self::CommandCode => (
                "Open your Command Code dashboard",
                "https://commandcode.ai/studio",
            ),
        }
    }
}

fn meter(label: &str, used_percent: f64, meta: String) -> Meter {
    Meter {
        label: label.into(),
        // The bar takes a share of one.
        used: Some((used_percent / 100.0).clamp(0.0, 1.0) as f32),
        meta,
    }
}

fn left(millis: i64, now: DateTime<Utc>) -> String {
    format!(
        " · resets in {}",
        duration((millis - now.timestamp_millis()).max(0) / 1000)
    )
}

/// The bars and lines an answer becomes.
pub fn figures(plan: Plan, answer: &Value, now: DateTime<Utc>) -> (Vec<Meter>, Vec<String>) {
    let mut meters = Vec::new();
    let mut lines = Vec::new();
    match plan {
        Plan::OpenCode => {
            for (key, label) in [
                ("rolling", "Right now"),
                ("weekly", "This week"),
                ("monthly", "This month"),
            ] {
                let window = &answer["usage"][key];
                let Some(percent) = window["percent"].as_f64() else {
                    continue;
                };
                let reset = window["resetsAt"]
                    .as_str()
                    .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                    .map(|at| left(at.timestamp_millis(), now))
                    .unwrap_or_default();
                meters.push(meter(
                    label,
                    percent,
                    format!("{}% used{reset}", percent.round()),
                ));
            }
        }
        Plan::CommandCode => {
            let credits = &answer["credits"];
            let sum: f64 = ["monthly", "purchased", "free"]
                .iter()
                .filter_map(|k| credits[*k].as_f64())
                .sum();
            if credits.is_object() {
                lines.push(format!("Credits left: ${sum:.2}"));
            }
            for (key, label) in [("fiveHour", "5 hours"), ("weekly", "This week")] {
                let window = &answer[key];
                let (Some(used), Some(cap)) = (window["used"].as_f64(), window["cap"].as_f64())
                else {
                    continue;
                };
                let percent = if cap > 0.0 { used / cap * 100.0 } else { 0.0 };
                let reset = window["resetAtMs"]
                    .as_i64()
                    .map(|at| left(at, now))
                    .unwrap_or_default();
                meters.push(meter(
                    label,
                    percent,
                    format!("${used:.2} of ${cap:.2}{reset}"),
                ));
                if window["exceeded"] == true {
                    lines.push(format!("Cap reached: {label}."));
                }
            }
            if let Some(at) = answer["renewsAt"]
                .as_str()
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            {
                lines.push(format!("Renews {}.", at.format("%-d %b")));
            }
        }
    }
    (meters, lines)
}

/// Adds the plan's models that are not listed yet; answers (added, already there).
pub(super) async fn add_models(
    models: &Models,
    plan: Plan,
    provider_id: &str,
    key: &str,
) -> Result<(usize, usize), String> {
    let host = models.host();
    let listed = match plan {
        Plan::OpenCode => host.call("opencode_models", json!({})).await?["data"].clone(),
        Plan::CommandCode => {
            host.call("commandcode_list_models", json!({ "apiKey": key }))
                .await?
        }
    };
    let (mut added, mut there) = (0, 0);
    for entry in listed.as_array().into_iter().flatten() {
        let Some(id) = entry["id"]
            .as_str()
            .map(str::trim)
            .filter(|i| !i.is_empty())
        else {
            continue;
        };
        if models.read(|s| s.models_of(provider_id).iter().any(|m| m.model_key == id)) {
            there += 1;
            continue;
        }
        // Limits and abilities the list does not say are filled from models.dev
        // by the page.
        let mut row = Model::new(provider_id, id);
        row.label = entry["name"].as_str().map(str::to_string);
        row.context_window = entry["contextLength"].as_i64();
        row.supports_tool_stream = true;
        if plan == Plan::CommandCode {
            row.supports_thinking = !id.to_lowercase().starts_with("minimax");
        }
        models.add_model(row).await?;
        added += 1;
    }
    Ok((added, there))
}

pub struct PlanCard {
    models: Arc<Models>,
    provider_id: String,
    plan: Plan,
    look_only: bool,
    /// The key the answers below were read with.
    read_for: Option<String>,
    usage: Option<Result<Value, String>>,
    /// Command Code's own sign-in on this PC.
    status: Value,
    /// OpenCode: the key its own program keeps, offered while the row has none.
    local_key: Option<String>,
    looked_in: Option<String>,
    busy: bool,
    note: Option<String>,
    error: Option<String>,
    /// Command Code: the link of a browser sign-in under way.
    link: Option<String>,
}

impl PlanCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        plan: Plan,
        look_only: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut card = Self {
            models,
            provider_id,
            plan,
            look_only,
            read_for: None,
            usage: None,
            status: Value::Null,
            local_key: None,
            looked_in: None,
            busy: false,
            note: None,
            error: None,
            link: None,
        };
        if !look_only {
            card.read(cx);
        }
        card
    }

    fn key(&self) -> String {
        self.models.read(|s| {
            s.provider(&self.provider_id)
                .map(|p| p.api_key.trim().to_string())
                .unwrap_or_default()
        })
    }

    fn connected(&self) -> bool {
        !self.key().is_empty() || self.status["signedIn"] == true
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        let plan = self.plan;
        let key = self.key();
        self.read_for = Some(key.clone());
        cx.spawn(async move |this, cx| {
            let (mut status, mut local_key, mut looked_in) = (Value::Null, None, None);
            match plan {
                Plan::CommandCode => match host.call("commandcode_auth_status", json!({})).await {
                    Ok(answer) => status = answer,
                    Err(e) => {
                        let _ = this.update(cx, |card, _| card.error = Some(e));
                    }
                },
                // Looked for only while there is no key to replace.
                Plan::OpenCode if key.is_empty() => {
                    local_key = host
                        .call("opencode_local_key", json!({}))
                        .await
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string));
                    if local_key.is_none() {
                        looked_in = host
                            .call("opencode_auth_path", json!({}))
                            .await
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string));
                    }
                }
                Plan::OpenCode => {}
            }
            let usage = match plan {
                Plan::OpenCode if !key.is_empty() => {
                    Some(host.call("opencode_usage", json!({ "apiKey": key })).await)
                }
                Plan::CommandCode if !key.is_empty() || status["signedIn"] == true => Some(
                    host.call("commandcode_usage_get", json!({ "apiKey": key }))
                        .await,
                ),
                _ => None,
            };
            let _ = this.update(cx, |card, cx| {
                card.status = status;
                card.local_key = local_key;
                card.looked_in = looked_in;
                card.usage = usage;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn use_local_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.local_key.clone() else {
            return;
        };
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        cx.spawn(async move |this, cx| {
            let saved = models
                .edit_provider(&id, move |p| p.api_key = key.clone())
                .await;
            let _ = this.update(cx, |card, cx| {
                card.error = saved.err();
                card.read(cx);
            });
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let (models, id, plan) = (self.models.clone(), self.provider_id.clone(), self.plan);
        let key = self.key();
        self.busy = true;
        self.note = None;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = add_models(&models, plan, &id, &key).await;
            let _ = this.update(cx, |card, cx| {
                card.busy = false;
                match done {
                    Ok((0, there)) => {
                        card.note = Some(format!("All {there} models are already listed."))
                    }
                    Ok((added, _)) => {
                        let noun = if added == 1 { "model" } else { "models" };
                        card.note = Some(format!(
                            "Added {added} {noun}. Remove any you don't want under Models."
                        ));
                    }
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The browser opens; the engine waits for it to come back.
    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.error = None;
        cx.spawn(async move |this, cx| {
            let link = host
                .call("commandcode_auth_login_begin", json!({}))
                .await
                .and_then(|v| {
                    v.as_str()
                        .or_else(|| v["url"].as_str())
                        .map(str::to_string)
                        .ok_or_else(|| "The engine gave no sign-in link.".to_string())
                });
            let waiting = this.update(cx, |card, cx| {
                match link {
                    Ok(url) => {
                        // Only the provider's own page is handed to Windows.
                        if sign_in_page::is_own(&url, sign_in_page::COMMAND_CODE) {
                            cx.open_url(&url);
                            card.link = Some(url);
                        } else {
                            card.error = Some(sign_in_page::REFUSED.into());
                        }
                    }
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
                card.link.is_some()
            });
            if !waiting.unwrap_or(false) {
                return;
            }
            let done = host.call("commandcode_auth_login_wait", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                // Cancelled meanwhile: nothing to say.
                if card.link.take().is_some() {
                    match done {
                        Ok(_) => card.read(cx),
                        Err(e) => card.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.link = None;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            if let Err(e) = host.call("commandcode_auth_cancel_login", json!({})).await {
                let _ = this.update(cx, |card, cx| {
                    card.error = Some(e);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let done = host.call("commandcode_auth_logout", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                card.error = done.err();
                card.read(cx);
            });
        })
        .detach();
    }

    fn set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        cx.spawn(async move |this, cx| {
            let saved = models.edit_provider(&id, move |p| p.enabled = on).await;
            let _ = this.update(cx, |card, cx| {
                card.error = saved.err();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PlanCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return div();
        };
        let plan = self.plan;
        if self.look_only {
            return super::not_read_card(&provider.id, plan.name(), cx);
        }
        // A key typed below is read with, once.
        if self.read_for.as_deref() != Some(provider.api_key.trim()) {
            self.read(cx);
        }
        let connected = self.connected();
        let answer = match &self.usage {
            Some(Ok(answer)) => Some(answer.clone()),
            _ => None,
        };
        let subtitle = if !connected {
            "Add your key below to start".to_string()
        } else {
            answer
                .as_ref()
                .and_then(|a| a["accountEmail"].as_str().or(a["accountName"].as_str()))
                .map(|who| format!("Signed in as {who}"))
                .unwrap_or_else(|| "Your plan's models, and how much of the plan is left".into())
        };
        let t = theme::get(cx);
        let (space, size) = (t.space, t.control.md);
        let badges: Vec<AnyElement> = answer
            .as_ref()
            .and_then(|a| a["planLabel"].as_str())
            .map(|label| ui::badge(label.to_string(), ui::Tone::Neutral, cx).into_any_element())
            .into_iter()
            .collect();
        let (label, url) = plan.website();
        let this = cx.entity().downgrade();
        let mut actions: Vec<AnyElement> = Vec::new();
        if connected {
            actions.push(
                ui::icon_button(
                    "plan-refresh",
                    ui::Name::Retry,
                    "Refresh plan usage",
                    size,
                    cx,
                )
                .on_click(cx.listener(|card, _, _, cx| card.read(cx)))
                .into_any_element(),
            );
        }
        actions.push(page_parts::web_button("plan-web", label, url, cx));
        actions.push(
            ui::switch(
                "plan-enable",
                provider.enabled,
                format!("Enable {}", plan.name()),
            )
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |card, cx| card.set_enabled(on, cx));
            })
            .into_any_element(),
        );
        let head = page_parts::card_head(&provider.id, plan.name(), subtitle, badges, actions, cx);
        let mut body = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space.s4)
            .p(space.s4);
        if let Some(error) = self.error.clone() {
            body = body.child(ui::inline_error(error, cx));
        }
        if let Some(link) = self.link.clone() {
            let copy = link.clone();
            body = body
                .child(page_parts::muted(link, cx).max_w(theme::COLUMN_WIDTH).truncate())
                .child(page_parts::muted("Waiting for the browser…", cx))
                .child(
                    div()
                        .flex()
                        .gap(space.s2)
                        .child(
                            ui::button("plan-copy-link", "Copy sign-in link", ui::ButtonKind::Secondary, cx)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                }),
                        )
                        .child(
                            ui::button("plan-cancel-signin", "Cancel", ui::ButtonKind::Ghost, cx)
                                .on_click(cx.listener(|card, _, _, cx| card.cancel_sign_in(cx))),
                        ),
                );
        }
        if !connected {
            if plan == Plan::CommandCode && self.link.is_none() {
                body = body.child(
                    ui::button("plan-sign-in", "Sign in with browser", ui::ButtonKind::Primary, cx)
                        .on_click(cx.listener(|card, _, _, cx| card.sign_in(cx))),
                );
            }
            if self.local_key.is_some() {
                body = body
                    .child(page_parts::muted(
                        "Aurora can use the OpenCode key already on this PC.",
                        cx,
                    ))
                    .child(
                        ui::button("plan-local-key", "Use my OpenCode key", ui::ButtonKind::Primary, cx)
                            .on_click(cx.listener(|card, _, _, cx| card.use_local_key(cx))),
                    );
            } else {
                body = body.child(page_parts::muted(
                    "Paste your key below and your plan shows here.",
                    cx,
                ));
                if let Some(path) = &self.looked_in {
                    body = body.child(page_parts::muted(
                        format!("No OpenCode sign-in found. Looked in {path}."),
                        cx,
                    ));
                }
            }
        } else {
            match &self.usage {
                None => body = body.child(page_parts::muted("Reading plan usage…", cx)),
                Some(Err(reason)) => {
                    let (words, retry) = parts::failed(reason, ui::ButtonKind::Secondary, cx);
                    body = body.child(
                        words.child(retry.on_click(cx.listener(|card, _, _, cx| card.read(cx)))),
                    );
                }
                Some(Ok(answer)) => {
                    let (meters, lines) = figures(plan, answer, Utc::now());
                    for meter in &meters {
                        body = body.child(parts::meter(meter, cx).w_full());
                    }
                    for line in lines {
                        body = body.child(page_parts::muted(line, cx));
                    }
                }
            }
            body = body.child(
                ui::button(
                    "plan-add",
                    if self.busy {
                        "Adding…"
                    } else {
                        "Add my plan's models"
                    },
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(self.busy)
                .on_click(cx.listener(|card, _, _, cx| card.add(cx))),
            );
            if let Some(note) = self.note.clone() {
                body = body.child(page_parts::muted(note, cx));
            }
            if plan == Plan::CommandCode && self.status["signedIn"] == true {
                body = body.child(
                    ui::button("plan-sign-out", "Sign out", ui::ButtonKind::Ghost, cx).on_click(
                        cx.listener(|_, _, window, cx| {
                            let this = cx.entity().downgrade();
                            ui::confirm(
                                window,
                                cx,
                                ui::Confirm {
                                    title: "Sign out here and in the CLI?".into(),
                                    message:
                                        "Aurora and the Command Code program share this sign-in."
                                            .into(),
                                    action: "Sign out".into(),
                                    destructive: true,
                                },
                                move |_, cx| {
                                    let _ = this.update(cx, |card, cx| card.sign_out(cx));
                                },
                            );
                        }),
                    ),
                );
            }
        }
        ui::card(cx).child(head).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{figures, Plan};
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn a_plan_answer_becomes_bars_and_lines() {
        let open = json!({"usage": {"weekly": {"percent": 40, "resetsAt": null}}});
        let (meters, _) = figures(Plan::OpenCode, &open, Utc::now());
        assert_eq!(meters.len(), 1);
        assert_eq!(meters[0].meta, "40% used");
        let code = json!({"credits": {"monthly": 2.0, "purchased": 1.0, "free": 0.0},
            "fiveHour": {"used": 5.0, "cap": 5.0, "exceeded": true}, "renewsAt": "2027-01-02T00:00:00Z"});
        let (meters, lines) = figures(Plan::CommandCode, &code, Utc::now());
        assert_eq!(meters[0].used, Some(1.0));
        assert_eq!(
            lines,
            [
                "Credits left: $3.00",
                "Cap reached: 5 hours.",
                "Renews 2 Jan."
            ]
        );
    }
}

#[cfg(test)]
mod add_tests {
    use aurora_models::sample::{self, Db};
    use aurora_models::Models;
    use gpui_kit::TestAppContext;
    use serde_json::json;

    use super::{add_models, Plan};

    #[gpui_kit::test]
    fn only_unlisted_plan_models_are_added(cx: &mut TestAppContext) {
        let (host, _) = sample::host(Db {
            providers: vec![sample::provider(
                "commandcode",
                "Command Code",
                "made-up-key",
                false,
            )],
            models: vec![sample::model("commandcode", "glm-made-up", 0)],
            ..Db::default()
        });
        host.answer(
            "commandcode_list_models",
            json!([{"id": "glm-made-up"}, {"id": "MiniMax-made-up", "contextLength": 1000}]),
        );
        let models = Models::new(host);
        let shared = models.clone();
        cx.update(|cx| {
            cx.spawn(async move |_| {
                shared.load().await.expect("loads");
                let done =
                    add_models(&shared, Plan::CommandCode, "commandcode", "made-up-key").await;
                assert_eq!(done, Ok((1, 1)));
            })
            .detach()
        });
        cx.run_until_parked();
        models.read(|s| {
            let rows = s.models_of("commandcode");
            let new = rows
                .iter()
                .find(|m| m.model_key == "MiniMax-made-up")
                .expect("added");
            assert_eq!(new.context_window, Some(1000));
            assert!(!new.supports_thinking);
        });
    }
}
