//! Modal: one provider row that shows one workspace at a time. Its token, its
//! region, its endpoints and its format all live on this card.

use aurora_theme::{Role, TextRole};
use std::sync::Arc;

use aurora_models::{Model, Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::{json, Value};

use super::modal_data as data;
use super::modal_steps::{apply, load_endpoints, new_token, provider_of, rows_of, save_workspace};
use crate::parts as page_parts;
use crate::picker::{picker, Picker};

pub const ID: &str = "modal";
const DASHBOARD: &str = "https://modal.com/";

#[derive(Default)]
struct Failures {
    switching: Option<String>,
    token: Option<String>,
    endpoints: Option<String>,
}

pub struct ModalCard {
    models: Arc<Models>,
    provider_id: String,
    look_only: bool,
    /// `None` until the CLI's cached status is read.
    cli: Option<Value>,
    saved: Value,
    billing: Option<Value>,
    /// One thing at a time: what is being done now.
    busy: Option<&'static str>,
    failures: Failures,
    /// When the endpoints shown were read here, and with which token.
    loaded: Option<(String, i64)>,
    note: Option<String>,
    /// The token known to belong to the workspace shown. A pasted one is not,
    /// until the gateway names its workspace.
    verified: String,
    /// The workspace just switched to, while it has no endpoints to name it.
    switched_to: Option<String>,
    token: Entity<ui::InputState>,
    workspaces: Option<Picker>,
    region: Option<Picker>,
    _typed: Subscription,
}

impl ModalCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        look_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved_token = provider_of(&models, &provider_id).api_key;
        let token = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("wk-….ws-…")
                .masked(true)
                .default_value(saved_token.clone())
        });
        // Saved when the field is left, not on every letter.
        let typed = cx.subscribe(&token, |card, _, event: &ui::InputEvent, cx| {
            if matches!(
                event,
                ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }
            ) {
                card.save_token(cx);
            }
        });
        let mut card = Self {
            models,
            provider_id,
            look_only,
            cli: None,
            saved: Value::Null,
            billing: None,
            busy: None,
            failures: Failures::default(),
            loaded: None,
            note: None,
            verified: saved_token,
            switched_to: None,
            token,
            workspaces: None,
            region: None,
            _typed: typed,
        };
        if !look_only {
            card.read(false, cx);
        }
        card
    }

    fn workspace(&self) -> Option<String> {
        let provider = provider_of(&self.models, &self.provider_id);
        data::current_workspace(
            provider.nickname.as_deref(),
            &rows_of(&self.models, &self.provider_id),
        )
        .or_else(|| self.switched_to.clone())
    }

    fn profiles(&self) -> Value {
        self.cli
            .as_ref()
            .map_or(Value::Null, |c| c["profiles"].clone())
    }

    /// The CLI's status, the saved workspaces and this month's spend. Without
    /// `ask`, each answer is the one Aurora already has.
    fn read(&mut self, ask: bool, cx: &mut Context<Self>) {
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let cli = host
                .call("modal_cli_status", json!({ "refresh": ask }))
                .await;
            let saved = host.call("modal_workspaces", json!({})).await;
            let Ok(profile) = this.update(cx, |card, cx| {
                match cli {
                    Ok(cli) => card.cli = Some(cli),
                    Err(e) => {
                        card.cli = Some(Value::Null);
                        card.note = Some(e);
                    }
                }
                match saved {
                    Ok(saved) => card.saved = saved,
                    Err(e) => card.failures.switching = Some(e),
                }
                cx.notify();
                data::profile_for(&card.profiles(), card.workspace().as_deref())
            }) else {
                return;
            };
            // Spend is this workspace's, read through the login that is its own.
            let billing = match profile {
                Some(profile) => host
                    .call(
                        "modal_cli_billing_summary",
                        json!({ "profile": profile, "cycle": "this month", "refresh": ask }),
                    )
                    .await
                    .ok(),
                None => None,
            };
            let _ = this.update(cx, |card, cx| {
                card.billing = billing;
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the saved list again after something changed it.
    fn read_saved(&mut self, cx: &mut Context<Self>) {
        self.read(false, cx);
    }

    fn save_token(&mut self, cx: &mut Context<Self>) {
        let typed = self.token.read(cx).value().trim().to_string();
        if typed == provider_of(&self.models, &self.provider_id).api_key {
            return;
        }
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        cx.spawn(async move |this, cx| {
            let saved = models
                .edit_provider(&id, move |p| p.api_key = typed.clone())
                .await;
            let _ = this.update(cx, |card, cx| {
                card.failures.token = saved.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn show_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = provider_of(&self.models, &self.provider_id).api_key;
        self.token
            .update(cx, |input, cx| input.set_value(kept, window, cx));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        self.read(true, cx);
        if !self.token.read(cx).value().trim().is_empty() {
            let url = provider_of(&self.models, &self.provider_id).base_url;
            self.load(url, false, cx);
        }
    }

    /// Fetches the endpoint list with the token in the field.
    fn load(&mut self, base_url: String, commit_url: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let token = self.token.read(cx).value().trim().to_string();
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        let executor = cx.background_executor().clone();
        self.busy = Some("Loading endpoints…");
        self.failures.endpoints = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            // A pasted token is saved first, so the row and the field agree.
            let kept = token.clone();
            let saved = models
                .edit_provider(&id, move |p| p.api_key = kept.clone())
                .await;
            let found = match saved {
                Ok(()) => {
                    load_endpoints(
                        &models, &id, &base_url, &token, commit_url, false, &executor,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |card, cx| {
                card.busy = None;
                match found {
                    Ok(Some(workspace)) => {
                        card.switched_to = Some(workspace);
                        card.loaded = Some((token.clone(), chrono::Utc::now().timestamp_millis()));
                        card.verified = token;
                        card.read_saved(cx);
                    }
                    Ok(None) => {}
                    // Say what was NOT done, so a region does not look half changed.
                    Err(e) if commit_url => {
                        card.failures.endpoints = Some(format!("{e} The region is unchanged."));
                    }
                    Err(e) => card.failures.endpoints = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows another workspace. One Aurora holds is restored as it was left;
    /// one only the CLI knows gets its token created, once.
    fn switch_to(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.workspace();
        if self.busy.is_some() || current.as_deref() == Some(name.as_str()) || name.is_empty() {
            return;
        }
        let Some(option) = data::options(&self.saved, &self.profiles())
            .into_iter()
            .find(|w| w.name == name)
        else {
            return;
        };
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        let provider = provider_of(&models, &id);
        let region =
            data::region_of(&provider.base_url).unwrap_or_else(|| data::DEFAULT_REGION.into());
        // Leaving must lose nothing. An unconfirmed token is not filed here.
        let leaving = current
            .filter(|_| !provider.api_key.trim().is_empty())
            .map(|w| {
                let token = (provider.api_key == self.verified)
                    .then(|| provider.api_key.clone())
                    .unwrap_or_default();
                (w, token)
            });
        let executor = cx.background_executor().clone();
        self.busy = Some("Switching…");
        self.failures = Failures::default();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut endpoints = None;
            let done: Result<String, String> = async {
                if let Some((left, token)) = &leaving {
                    save_workspace(&models, left, token, &region, &rows_of(&models, &id)).await?;
                }
                match &option.profile {
                    Some(profile) => {
                        let token = new_token(&models, profile).await?;
                        // Kept before anything else: Modal shows it only once.
                        save_workspace(&models, &name, &token, &region, &[]).await?;
                        apply(&models, &id, &name, &token, &region, Vec::new()).await?;
                        let url = data::gateway_url(&region);
                        endpoints =
                            load_endpoints(&models, &id, &url, &token, false, true, &executor)
                                .await
                                .err();
                        Ok(token)
                    }
                    None => {
                        let record = models
                            .host()
                            .call("modal_use_workspace", json!({ "workspace": name }))
                            .await?;
                        let token = record["token"].as_str().unwrap_or_default().to_string();
                        let region = record["region"].as_str().unwrap_or(&region).to_string();
                        let rows = record["models"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|row| serde_json::from_value::<Model>(row.clone()))
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|e| {
                                format!("A saved model of {name} could not be read: {e}")
                            })?;
                        apply(&models, &id, &name, &token, &region, rows).await?;
                        Ok(token)
                    }
                }
            }
            .await;
            let _ = this.update_in(cx, |card, window, cx| {
                card.busy = None;
                match done {
                    Ok(token) => {
                        card.switched_to = Some(name);
                        card.verified = token;
                        card.failures.endpoints = endpoints;
                        card.billing = None;
                        card.show_token(window, cx);
                        card.read_saved(cx);
                    }
                    Err(e) => card.failures.switching = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Creates a token for the workspace shown, and only for that one.
    fn create_token(&mut self, profile: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        let url = provider_of(&models, &id).base_url;
        let workspace = self.workspace().unwrap_or_default();
        let executor = cx.background_executor().clone();
        self.busy = Some("Creating a token…");
        self.failures = Failures::default();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut endpoints = None;
            let done: Result<String, String> = async {
                let token = new_token(&models, &profile).await?;
                let region = data::region_of(&url).unwrap_or_else(|| data::DEFAULT_REGION.into());
                save_workspace(&models, &workspace, &token, &region, &rows_of(&models, &id))
                    .await?;
                let kept = token.clone();
                models
                    .edit_provider(&id, move |p| p.api_key = kept.clone())
                    .await?;
                endpoints = load_endpoints(&models, &id, &url, &token, false, true, &executor)
                    .await
                    .err();
                Ok(token)
            }
            .await;
            let _ = this.update_in(cx, |card, window, cx| {
                card.busy = None;
                match done {
                    Ok(token) => {
                        card.verified = token;
                        card.failures.endpoints = endpoints;
                        card.show_token(window, cx);
                        card.read_saved(cx);
                    }
                    Err(e) => card.failures.token = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn change_region(&mut self, region: String, cx: &mut Context<Self>) {
        let provider = provider_of(&self.models, &self.provider_id);
        if region == "custom" || data::region_of(&provider.base_url).as_deref() == Some(&region) {
            return;
        }
        let url = data::gateway_url(&region);
        if self.token.read(cx).value().trim().is_empty() {
            self.edit(move |p| p.base_url = url.clone(), cx);
        } else {
            // Stored only if the new gateway answers.
            self.load(url, true, cx);
        }
    }

    fn edit(&mut self, change: impl Fn(&mut Provider) + 'static, cx: &mut Context<Self>) {
        let (models, id) = (self.models.clone(), self.provider_id.clone());
        cx.spawn(async move |this, cx| {
            let saved = models.edit_provider(&id, change).await;
            let _ = this.update(cx, |card, cx| {
                card.failures.endpoints = saved.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.busy = Some("Finish signing in in the browser…");
        self.note = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = host.call("modal_cli_sign_in", json!({})).await;
            let _ = this.update(cx, |card, cx| {
                card.busy = None;
                card.note = Some(match result {
                    Ok(done) => format!(
                        "Signed in to {}. Pick it under Workspace to set it up.",
                        done["workspace"].as_str().unwrap_or("the workspace")
                    ),
                    Err(e) => e,
                });
                card.read(true, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

fn row(label: &'static str, control: impl IntoElement, hint: String, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(t.space.s1h)
        .child(div().text_role(Role::Name, cx).child(label))
        .child(control)
        .child(page_parts::muted(hint, cx))
}

impl Render for ModalCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let provider = provider_of(&self.models, &self.provider_id);
        if self.look_only {
            return super::not_read_card(ID, "Modal", cx);
        }
        let rows = rows_of(&self.models, &self.provider_id);
        let workspace = self.workspace();
        let profiles = self.profiles();
        let has_token = !self.token.read(cx).value().trim().is_empty();
        let region = data::region_of(&provider.base_url);
        let region_label = region
            .as_deref()
            .and_then(|r| data::REGIONS.iter().find(|(v, _)| *v == r))
            .map_or("its own address", |(_, label)| label);
        let subtitle = match &workspace {
            None if !has_token => "Not set up yet: choose a workspace below".to_string(),
            None => "Token saved: load the endpoints to see whose it is".into(),
            Some(w) if !has_token => format!("{w} has no token yet"),
            Some(_) if rows.is_empty() => "Token saved: load this workspace's endpoints".into(),
            Some(_) => format!(
                "{} {} through {region_label}",
                rows.len(),
                if rows.len() == 1 {
                    "endpoint"
                } else {
                    "endpoints"
                }
            ),
        };
        let subtitle = match &self.billing {
            Some(b) => format!(
                "{subtitle} · ${:.2} this month (${:.2} tokens)",
                b["billedCost"].as_f64().unwrap_or(0.0),
                b["llmTokensCost"].as_f64().unwrap_or(0.0)
            ),
            None => subtitle,
        };

        // The breakdown behind the spend, on hover.
        let breakdown = self.billing.as_ref().map(|b| {
            let money = |key: &str| b[key].as_f64().unwrap_or(0.0);
            let mut parts = vec![
                format!("${:.2} tokens", money("llmTokensCost")),
                format!("${:.2} endpoint compute", money("endpointCost")),
            ];
            if money("otherCost") > 0.0 {
                parts.push(format!("${:.2} volumes and other", money("otherCost")));
            }
            if money("creditsApplied") > 0.0 {
                parts.push(format!("${:.2} credits applied", money("creditsApplied")));
            }
            parts.push("Modal reports spend, not a balance.".into());
            SharedString::from(parts.join(" · "))
        });
        let t = theme::get(cx);
        let (space, size) = (t.space, t.control.md);
        let badges: Vec<AnyElement> = workspace
            .clone()
            .map(|w| ui::badge(w, ui::Tone::Neutral, cx).into_any_element())
            .into_iter()
            .collect();
        let this = cx.entity().downgrade();
        let busy = self.busy.is_some();
        let actions = vec![
            ui::icon_button("modal-refresh", ui::Name::Retry, "Read again", size, cx)
                .disabled(busy)
                .on_click(cx.listener(|card, _, _, cx| card.refresh(cx)))
                .into_any_element(),
            page_parts::web_button("modal-web", "Open the Modal dashboard", DASHBOARD, cx),
            ui::switch("modal-enable", provider.enabled, "Enable Modal")
                .on_change(move |on, _, cx| {
                    let _ = this.update(cx, |card, cx| card.edit(move |p| p.enabled = on, cx));
                })
                .into_any_element(),
        ];
        let head = page_parts::card_head(ID, "Modal", subtitle, badges, actions, cx);
        let head = match breakdown {
            Some(words) => div()
                .id("modal-spend")
                .tooltip(ui::tooltip(words))
                .child(head)
                .into_any_element(),
            None => head.into_any_element(),
        };
        let mut body = div().flex().flex_col().gap(space.s4).p(space.s4);
        if let Some(doing) = self.busy {
            body = body.child(page_parts::muted(doing, cx));
        }

        // Workspace.
        let mut choices: Vec<ui::Choice> = data::options(&self.saved, &profiles)
            .into_iter()
            .map(|w| {
                let meta = match w.endpoints {
                    None => "set up".to_string(),
                    Some(1) => "1 endpoint".into(),
                    Some(n) => format!("{n} endpoints"),
                };
                ui::Choice::new(w.name.clone(), w.name).meta(meta)
            })
            .collect();
        if workspace.is_none() {
            choices.insert(0, ui::Choice::new("", "Not set up"));
        }
        let dropdown = picker(
            &mut self.workspaces,
            choices,
            workspace.clone().unwrap_or_default(),
            Self::switch_to,
            window,
            cx,
        )
        .disabled(busy);
        body = body.child(row(
            "Workspace",
            dropdown,
            "A chat runs only on the workspace it was started on.".into(),
            cx,
        ));
        if let Some(error) = self.failures.switching.clone() {
            body = body.child(ui::inline_error(error, cx));
        }

        // Proxy token.
        let profile = data::profile_for(&profiles, workspace.as_deref());
        let installed = self.cli.as_ref().is_some_and(|c| c["installed"] == true);
        let mint = profile.filter(|_| installed);
        let mut control = div().flex().flex_wrap().items_center().gap(space.s2).child(
            ui::password(&self.token)
                .revealable()
                .width(theme::COLUMN_WIDTH * 0.6),
        );
        if let Some(profile) = mint.clone() {
            let label = if has_token {
                "Replace token"
            } else {
                "Create token"
            };
            control = control.child(
                ui::button("modal-token", label, ui::ButtonKind::Secondary, cx)
                    .disabled(busy)
                    .on_click(cx.listener(move |card, _, window, cx| {
                        let profile = profile.clone();
                        if !has_token {
                            card.create_token(profile, window, cx);
                            return;
                        }
                        let this = cx.entity().downgrade();
                        ui::confirm(
                            window,
                            cx,
                            ui::Confirm {
                                title: "Replace this workspace's token?".into(),
                                message: "The current one keeps working and billing until you delete it in Modal.".into(),
                                action: "Replace token".into(),
                                destructive: true,
                            },
                            move |window, cx| {
                                let profile = profile.clone();
                                let _ = this.update(cx, |card, cx| {
                                    card.create_token(profile, window, cx)
                                });
                            },
                        );
                    })),
            );
        }
        let hint = match (&workspace, mint.is_some()) {
            (None, _) => "Paste a proxy token, or choose a workspace above.".to_string(),
            (Some(w), true) => format!("One token for everything in {w}."),
            (Some(w), false) => format!("One token for everything in {w}. Paste it from Modal."),
        };
        body = body.child(row("Proxy token", control, hint, cx));
        if let Some(error) = self.failures.token.clone() {
            body = body.child(ui::inline_error(error, cx));
        }

        // Endpoints.
        let list = if rows.is_empty() {
            div().child(
                ui::button("modal-load", "Load endpoints", ui::ButtonKind::Primary, cx)
                    .disabled(busy || !has_token)
                    .on_click(cx.listener(|card, _, _, cx| {
                        let url = provider_of(&card.models, &card.provider_id).base_url;
                        card.load(url, false, cx);
                    })),
            )
        } else {
            // Said only for the token they were read with.
            let read = self
                .loaded
                .as_ref()
                .filter(|(token, _)| *token == self.verified)
                .map(|(_, at)| {
                    let when = super::view::ago(*at, chrono::Utc::now().timestamp_millis());
                    format!("Updated {when} ago")
                });
            div()
                .flex()
                .flex_col()
                .gap(space.s1)
                .child(
                    div().flex().flex_wrap().gap(space.s1h).children(
                        rows.iter()
                            .map(|m| ui::badge(m.display_label(), ui::Tone::Neutral, cx)),
                    ),
                )
                .children(read.map(|words| page_parts::muted(words, cx)))
        };
        body = body.child(row(
            "Endpoints",
            list,
            "None running. Start one with `modal endpoint create`.".into(),
            cx,
        ));
        if let Some(error) = self.failures.endpoints.clone() {
            body = body.child(ui::inline_error(error, cx));
        }

        // Region.
        let mut regions: Vec<ui::Choice> = data::REGIONS
            .iter()
            .map(|(value, label)| ui::Choice::new(*value, *label))
            .collect();
        if region.is_none() && !provider.base_url.trim().is_empty() {
            regions.push(ui::Choice::new("custom", "Custom URL"));
        }
        let dropdown = picker(
            &mut self.region,
            regions,
            region.unwrap_or_else(|| "custom".into()),
            |card, value, _, cx| card.change_region(value, cx),
            window,
            cx,
        )
        .disabled(busy);
        body = body.child(row(
            "Region",
            dropdown,
            "Where your requests go.".into(),
            cx,
        ));

        // API format.
        let wire = provider
            .provider_type
            .as_deref()
            .filter(|t| data::WIRES.iter().any(|w| w.0 == *t))
            .unwrap_or("modal")
            .to_string();
        let detail = data::WIRES.iter().find(|w| w.0 == wire).map_or("", |w| w.2);
        let this = cx.entity().downgrade();
        let formats = ui::segmented(
            "modal-wire",
            "Modal API format",
            data::WIRES.map(|w| (w.0, w.1)),
            wire,
        )
        .on_change(move |next, _, cx| {
            let next = next.to_string();
            let _ = this.update(cx, |card, cx| {
                card.edit(move |p| p.provider_type = Some(next.clone()), cx)
            });
        });
        body = body.child(row("API format", formats, detail.to_string(), cx));

        // The CLI: what was found, and signing in to another workspace.
        let words = match &self.cli {
            None => "Looking for the Modal CLI…".to_string(),
            Some(cli) if cli["installed"] != true => {
                "Modal CLI not installed. Run `pip install modal`.".into()
            }
            Some(cli) => {
                let version = cli["version"].as_str().map(|v| format!(" {v}")).unwrap_or_default();
                let names: Vec<&str> = profiles
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p["workspace"].as_str().filter(|w| !w.is_empty()).or_else(|| p["name"].as_str()))
                    .collect();
                if names.is_empty() {
                    format!("Modal CLI{version} · not signed in to any workspace")
                } else {
                    format!("Modal CLI{version} · signed in to {}", names.join(", "))
                }
            }
        };
        let mut cli = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s3)
            .child(page_parts::muted(words, cx));
        if installed {
            cli = cli.child(
                ui::button(
                    "modal-sign-in",
                    "Sign in to a workspace",
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(busy)
                .on_click(cx.listener(|card, _, _, cx| card.sign_in(cx))),
            );
        }
        body = body.child(cli);
        if let Some(note) = self.note.clone() {
            body = body.child(page_parts::muted(note, cx));
        }
        ui::card(cx).child(head).child(body)
    }
}

#[cfg(test)]
#[path = "modal_tests.rs"]
mod tests;
