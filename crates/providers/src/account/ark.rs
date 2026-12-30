//! Volcano Ark's Coding Plan (`ArkUsageCard`): the three windows a plan is
//! metered in. The API key cannot read the account, so this asks for a sign-in
//! to Volcano's console beside it.

use std::sync::Arc;

use aurora_models::{Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::{DateTime, Utc};
use gpui_kit::*;
use serde_json::{json, Value};

use super::parts;
use super::view::{ago, duration, Meter};
use crate::parts as page_parts;

const CONSOLE: &str =
    "https://console.volcengine.com/ark/region:cn-beijing/subscription/coding-plan";

/// Why a second sign-in stands beside a working API key.
const WHY: &str = "Sign in to see how much of your plan is left.";

pub fn is_ark(provider: &Provider) -> bool {
    provider.id == "ark"
        || provider
            .provider_type
            .as_deref()
            .is_some_and(|kind| kind.to_lowercase().starts_with("ark"))
}

/// Volcano's figures start very small: a tenth of a percent is not zero.
fn used_label(percent: f64) -> String {
    if percent > 0.0 && percent < 0.1 {
        "<0.1% used".into()
    } else if percent < 10.0 {
        format!("{percent:.1}% used")
    } else {
        format!("{}% used", percent.round())
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Figures {
    /// `Pro`; a tier not known yet is shown by its own name.
    pub tier: Option<String>,
    /// Volcano's word, only when it is not the ordinary one.
    pub status: Option<String>,
    pub bonus: bool,
    /// `renews 11 Oct 2026`.
    pub renews: Option<String>,
    /// Only the windows Volcano reported.
    pub meters: Vec<Meter>,
}

pub fn figures(usage: &Value, now: DateTime<Utc>) -> Figures {
    let text = |key: &str| usage[key].as_str().filter(|s| !s.is_empty());
    let meters = [
        ("window_session", "Right now"),
        ("window_week", "This week"),
        ("window_month", "This month"),
    ]
    .into_iter()
    .filter_map(|(key, label)| {
        let window = &usage[key];
        let percent = window["used_percent"].as_f64()?;
        let resets = window["resets_at_unix"].as_i64().map(|at| {
            let left = at - now.timestamp();
            if left <= 0 {
                " · resets now".to_string()
            } else {
                format!(" · resets in {}", duration(left))
            }
        });
        Some(Meter {
            label: label.into(),
            used: Some((percent / 100.0).clamp(0.0, 1.0) as f32),
            meta: format!("{}{}", used_label(percent), resets.unwrap_or_default()),
        })
    })
    .collect();
    Figures {
        tier: text("tier").map(|tier| {
            let mut letters = tier.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default()
        }),
        status: text("status")
            .filter(|status| !status.eq_ignore_ascii_case("running"))
            .map(str::to_string),
        bonus: usage["has_reward"] == true,
        renews: text("expires_at")
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            .map(|at| format!("renews {}", at.format("%-d %b %Y"))),
        meters,
    }
}

enum State {
    Loading,
    SignedOut,
    /// The sign-in window is open.
    Connecting,
    Connected {
        account: Option<String>,
    },
}

pub struct ArkCard {
    models: Arc<Models>,
    provider_id: String,
    look_only: bool,
    state: State,
    usage: Option<Result<Value, String>>,
    read_at: i64,
    error: Option<String>,
    turn: u64,
}

impl ArkCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        look_only: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut card = Self {
            models,
            provider_id,
            look_only,
            state: State::Loading,
            usage: None,
            read_at: 0,
            error: None,
            turn: 0,
        };
        if !look_only {
            card.status(cx);
        }
        card
    }

    fn status(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let answer = host.call("ark_session_status", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                match answer {
                    Ok(status) if status["connected"] == true => {
                        card.state = State::Connected {
                            account: status["account_id"].as_str().map(str::to_string),
                        };
                        card.read(cx);
                    }
                    Ok(_) => card.state = State::SignedOut,
                    Err(e) => {
                        card.state = State::SignedOut;
                        card.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        let turn = self.turn;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let usage = host.call("ark_usage", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                if card.turn == turn {
                    card.read_at = Utc::now().timestamp_millis();
                    card.usage = Some(usage);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The engine opens Volcano's page and answers when the person has signed
    /// in, or closed it.
    fn connect(&mut self, cx: &mut Context<Self>) {
        self.state = State::Connecting;
        self.error = None;
        self.turn += 1;
        let turn = self.turn;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let answer = host.call("ark_connect", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                if card.turn != turn {
                    return;
                }
                match answer {
                    Ok(account) => {
                        card.state = State::Connected {
                            account: account["account_id"].as_str().map(str::to_string),
                        };
                        card.usage = None;
                        card.read(cx);
                    }
                    Err(e) => {
                        card.state = State::SignedOut;
                        card.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let done = host.call("ark_disconnect", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                match done {
                    Ok(_) => {
                        card.turn += 1;
                        card.state = State::SignedOut;
                        card.usage = None;
                        card.error = None;
                    }
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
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

impl Render for ArkCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return div();
        };
        if self.look_only {
            return super::not_read_card(&provider.id, "Volcano Ark", cx);
        }
        let figures = match &self.usage {
            Some(Ok(usage)) => figures(usage, Utc::now()),
            _ => Figures::default(),
        };
        let connected = matches!(self.state, State::Connected { .. });
        let subtitle = match &self.state {
            State::Loading => "Checking sign-in…".to_string(),
            State::SignedOut => "Quota is only reported to a signed-in console".into(),
            State::Connecting => "Waiting for the sign-in window…".into(),
            State::Connected { account } => {
                let who = account
                    .as_ref()
                    .map_or_else(|| "Signed in".to_string(), |id| format!("Account {id}"));
                match &figures.renews {
                    Some(renews) => format!("{who} · {renews}"),
                    None => who,
                }
            }
        };
        let t = theme::get(cx);
        let (space, size) = (t.space, t.control.md);
        let mut badges: Vec<AnyElement> = Vec::new();
        if let Some(tier) = figures.tier.clone() {
            badges.push(ui::badge(tier, ui::Tone::Success, cx).into_any_element());
        }
        if figures.bonus {
            badges.push(ui::badge("Bonus quota", ui::Tone::Success, cx).into_any_element());
        }
        if let Some(status) = figures.status.clone() {
            badges.push(ui::badge(status, ui::Tone::Warning, cx).into_any_element());
        }
        let mut actions: Vec<AnyElement> = Vec::new();
        if connected {
            actions.push(
                ui::icon_button("ark-refresh", ui::Name::Retry, "Refresh plan usage", size, cx)
                    .on_click(cx.listener(|card, _, _, cx| card.read(cx)))
                    .into_any_element(),
            );
        }
        actions.push(page_parts::web_button(
            "ark-web",
            "Open your Coding Plan page",
            CONSOLE,
            cx,
        ));
        let this = cx.entity().downgrade();
        actions.push(
            ui::switch("ark-enable", provider.enabled, "Enable Volcano Ark")
                .on_change(move |on, _, cx| {
                    let _ = this.update(cx, |card, cx| card.set_enabled(on, cx));
                })
                .into_any_element(),
        );
        let head = page_parts::card_head(&provider.id, "Volcano Ark", subtitle, badges, actions, cx);
        let mut body = div().flex().flex_col().items_start().gap(space.s4).p(space.s4);
        match &self.state {
            State::Loading => body = body.child(page_parts::muted("Checking sign-in…", cx)),
            State::SignedOut => {
                body = body.child(page_parts::muted(WHY, cx));
                if let Some(error) = self.error.clone() {
                    body = body.child(ui::inline_error(error, cx));
                }
                body = body.child(
                    ui::button("ark-connect", "Sign in to Volcano Engine", ui::ButtonKind::Primary, cx)
                        .on_click(cx.listener(|card, _, _, cx| card.connect(cx))),
                );
            }
            State::Connecting => {
                body = body.child(page_parts::muted(
                    "Sign in in the window that opened. Close it to cancel.",
                    cx,
                ));
            }
            State::Connected { .. } => {
                if let Some(error) = self.error.clone() {
                    body = body.child(ui::inline_error(error, cx));
                }
                match &self.usage {
                    None => body = body.child(page_parts::muted("Reading plan usage…", cx)),
                    // An expired sign-in is refused here first.
                    Some(Err(reason)) => {
                        let (words, retry) =
                            parts::failed(reason, ui::ButtonKind::Secondary, cx);
                        body = body.child(
                            words
                                .child(retry.on_click(cx.listener(|card, _, _, cx| card.read(cx))))
                                .child(
                                    ui::button("ark-again", "Sign in again", ui::ButtonKind::Ghost, cx)
                                        .on_click(cx.listener(|card, _, _, cx| card.connect(cx))),
                                ),
                        );
                    }
                    Some(Ok(_)) => {
                        for meter in &figures.meters {
                            body = body.child(parts::meter(meter, cx).w_full());
                        }
                        if figures.meters.is_empty() {
                            body = body.child(page_parts::muted(
                                "No limits found. Is your Coding Plan active?",
                                cx,
                            ));
                        }
                    }
                }
                let updated = (self.read_at > 0)
                    .then(|| format!("Updated {} ago", ago(self.read_at, Utc::now().timestamp_millis())));
                let busy = self.usage.is_none();
                body = body.child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(space.s3)
                        .child(page_parts::muted(updated.unwrap_or_default(), cx))
                        .child(
                            ui::button("ark-leave", "Disconnect", ui::ButtonKind::Ghost, cx)
                                .disabled(busy)
                                .on_click(cx.listener(|_, _, window, cx| {
                                    let this = cx.entity().downgrade();
                                    ui::confirm(
                                        window,
                                        cx,
                                        ui::Confirm {
                                            title: "Disconnect Volcano Ark?".into(),
                                            message: "Only stops the quota readout. Your key and models keep working.".into(),
                                            action: "Disconnect".into(),
                                            destructive: true,
                                        },
                                        move |_, cx| {
                                            let _ = this.update(cx, |card, cx| card.disconnect(cx));
                                        },
                                    );
                                })),
                        ),
                );
            }
        }
        ui::card(cx).child(head).child(body)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aurora_host::{FakeHost, Host};
    use aurora_models::sample::{self, Db};
    use aurora_models::Models;
    use chrono::{TimeZone, Utc};
    use gpui_kit::{AppContext as _, TestAppContext};
    use serde_json::json;

    use super::{figures, ArkCard, State};

    fn made_up() -> Arc<FakeHost> {
        sample::host(Db {
            providers: vec![sample::provider("ark", "Volcano Ark", "made-up-key", false)],
            ..Db::default()
        })
        .0
    }

    fn state_of(card: &ArkCard) -> &'static str {
        match card.state {
            State::Loading => "loading",
            State::SignedOut => "signed out",
            State::Connecting => "connecting",
            State::Connected { .. } => "connected",
        }
    }

    #[gpui_kit::test]
    fn sign_in_is_waited_for_and_a_closed_window_is_said(cx: &mut TestAppContext) {
        let host = made_up();
        host.answer("ark_session_status", json!({"connected": false}))
            .fail("ark_connect", "The sign-in window was closed.");
        let models = Models::new(host.clone() as Arc<dyn Host>);
        let card = cx.new(|cx| ArkCard::new(models, "ark".into(), false, cx));
        cx.run_until_parked();
        card.read_with(cx, |card, _| assert_eq!(state_of(card), "signed out"));
        card.update(cx, |card, cx| card.connect(cx));
        card.read_with(cx, |card, _| assert_eq!(state_of(card), "connecting"));
        cx.run_until_parked();
        card.read_with(cx, |card, _| {
            assert_eq!(state_of(card), "signed out");
            assert_eq!(card.error.as_deref(), Some("The sign-in window was closed."));
        });
    }

    #[gpui_kit::test]
    fn a_connected_account_reads_its_windows_and_disconnects(cx: &mut TestAppContext) {
        let host = made_up();
        host.answer("ark_session_status", json!({"connected": true, "account_id": "21000"}))
            .answer("ark_usage", json!({"window_week": {"used_percent": 12}}))
            .answer("ark_disconnect", json!(null));
        let models = Models::new(host.clone() as Arc<dyn Host>);
        let card = cx.new(|cx| ArkCard::new(models, "ark".into(), false, cx));
        cx.run_until_parked();
        card.read_with(cx, |card, _| {
            assert_eq!(state_of(card), "connected");
            assert!(matches!(card.usage, Some(Ok(_))));
        });
        card.update(cx, |card, cx| card.disconnect(cx));
        cx.run_until_parked();
        card.read_with(cx, |card, _| {
            assert_eq!(state_of(card), "signed out");
            assert!(card.usage.is_none());
        });
    }

    #[gpui_kit::test]
    fn a_window_that_only_looks_asks_for_nothing(cx: &mut TestAppContext) {
        let host = made_up();
        let models = Models::new(host.clone() as Arc<dyn Host>);
        cx.new(|cx| ArkCard::new(models, "ark".into(), true, cx));
        cx.run_until_parked();
        assert!(host.calls().iter().all(|call| !call.command.starts_with("ark_")));
    }

    #[test]
    fn only_reported_windows_are_drawn_and_a_small_share_is_not_zero() {
        let now = Utc.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).single().unwrap();
        let usage = json!({"tier": "pro", "status": "Running", "has_reward": false,
            "expires_at": "2027-01-11T15:59:59Z", "something_new": {"a": 1},
            "window_session": {"used_percent": 0.04, "resets_at_unix": now.timestamp() + 3600},
            "window_week": null,
            "window_month": {"used_percent": 120}});
        let f = figures(&usage, now);
        assert_eq!(f.tier.as_deref(), Some("Pro"));
        assert_eq!(f.status, None, "the ordinary word is not shown");
        assert_eq!(f.renews.as_deref(), Some("renews 11 Jan 2027"));
        let said: Vec<(&str, &str)> =
            f.meters.iter().map(|m| (m.label.as_str(), m.meta.as_str())).collect();
        assert_eq!(said, [("Right now", "<0.1% used · resets in 1h"), ("This month", "120% used")]);
        assert_eq!(f.meters[1].used, Some(1.0));
        let lapsed = figures(&json!({"status": "Expired", "tier": "team"}), now);
        assert_eq!((lapsed.tier.as_deref(), lapsed.status.as_deref()), (Some("Team"), Some("Expired")));
        assert!(lapsed.meters.is_empty());
    }
}
