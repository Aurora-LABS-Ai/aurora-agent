//! A provider's Advanced tab: what shapes every request once the connection is
//! right (`ProviderAdvanced.tsx`, the headers editor, delete).

use std::sync::Arc;

use aurora_models::{Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::fields;
use crate::parts;
use crate::wires;

type Input = Entity<ui::InputState>;
type Area = Entity<ui::TextareaState>;

/// Aurora writes these providers' requests whole; there is nothing to add to.
fn owns_the_request(provider: &Provider) -> bool {
    matches!(
        provider.id.as_str(),
        "codex" | "claude-code" | "antigravity" | "cursor" | "modal"
    )
}

fn params_text(provider: &Provider) -> String {
    provider
        .custom_params
        .as_ref()
        .filter(|m| !m.is_empty())
        .and_then(|m| serde_json::to_string_pretty(m).ok())
        .unwrap_or_default()
}

pub enum Event {
    Deleted,
}

pub struct AdvancedTab {
    models: Arc<Models>,
    provider_id: String,
    temperature: Input,
    max_output: Input,
    params: Area,
    /// The stored parameters the field was last filled from.
    params_shown: String,
    params_error: Option<String>,
    aliases: Area,
    /// Typed since the last save.
    params_dirty: bool,
    aliases_dirty: bool,
    headers: Vec<(Input, Input)>,
    pub(crate) look_only: bool,
    /// The number fields show the saved row again at the next draw.
    revert: bool,
    error: Option<String>,
    /// Writes go one at a time, in the order they were made.
    writes: async_channel::Sender<Box<dyn Fn(&mut Provider)>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for AdvancedTab {}

fn input(
    value: String,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<AdvancedTab>,
) -> Input {
    cx.new(|cx| {
        ui::InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

fn area(
    value: String,
    placeholder: &'static str,
    rows: usize,
    window: &mut Window,
    cx: &mut Context<AdvancedTab>,
) -> Area {
    cx.new(|cx| {
        ui::TextareaState::new(window, cx)
            .rows(rows)
            .placeholder(placeholder)
            .default_value(value)
    })
}

fn watch_header(state: &Input, window: &mut Window, cx: &mut Context<AdvancedTab>) -> Subscription {
    cx.subscribe_in(state, window, |tab, _, event: &ui::InputEvent, _, cx| {
        if matches!(event, ui::InputEvent::Change) {
            tab.save_headers(cx);
        }
    })
}

impl AdvancedTab {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let provider = models
            .read(|s| s.provider(&provider_id).cloned())
            .unwrap_or_default();
        let shown = |v: Option<String>| v.unwrap_or_default();
        let temperature = input(
            shown(provider.default_temperature.map(|v| v.to_string())),
            "provider default",
            window,
            cx,
        );
        let max_output = input(
            shown(provider.default_max_tokens.map(|v| v.to_string())),
            "per model",
            window,
            cx,
        );
        let params_shown = params_text(&provider);
        let params = area(
            params_shown.clone(),
            "{\n  \"top_p\": 0.9\n}",
            4,
            window,
            cx,
        );
        let labels: std::collections::BTreeMap<String, String> = models.read(|s| {
            s.models_of(&provider_id)
                .into_iter()
                .filter_map(|m| Some((m.model_key.clone(), m.label.clone()?)))
                .collect()
        });
        let aliases = area(
            fields::alias_text(&labels),
            "claude-opus-4-5-20251101=Best\nclaude-3-5-haiku-20241022=Fast",
            3,
            window,
            cx,
        );
        let mut subscriptions = vec![
            cx.subscribe(&temperature, |tab, state, event: &ui::InputEvent, cx| {
                if matches!(event, ui::InputEvent::Change) {
                    let value = fields::number(&state.read(cx).value());
                    tab.edit(move |p| p.default_temperature = value, cx);
                }
            }),
            cx.subscribe(&max_output, |tab, state, event: &ui::InputEvent, cx| {
                if matches!(event, ui::InputEvent::Change) {
                    let value = fields::whole(&state.read(cx).value());
                    tab.edit(move |p| p.default_max_tokens = value, cx);
                }
            }),
            // The two text blocks are saved on leaving: a half typed object is
            // not a value anyone wants saved.
            cx.subscribe(&params, |tab, _, event: &ui::InputEvent, cx| match event {
                ui::InputEvent::Blur => tab.save_params(cx),
                ui::InputEvent::Change => {
                    tab.params_dirty = true;
                    if tab.params_error.take().is_some() {
                        cx.notify();
                    }
                }
                _ => {}
            }),
            cx.subscribe(&aliases, |tab, _, event: &ui::InputEvent, cx| match event {
                ui::InputEvent::Blur => tab.save_alias_text(cx),
                ui::InputEvent::Change => tab.aliases_dirty = true,
                _ => {}
            }),
        ];
        let headers: Vec<(Input, Input)> = provider
            .custom_headers
            .iter()
            .flatten()
            .map(|(k, v)| (k.clone(), fields::value_text(v)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(k, v)| {
                let key = input(k, "header — e.g. anthropic-beta", window, cx);
                let value = input(v, "value", window, cx);
                subscriptions.push(watch_header(&key, window, cx));
                subscriptions.push(watch_header(&value, window, cx));
                (key, value)
            })
            .collect();
        let (writes, jobs) = async_channel::unbounded::<Box<dyn Fn(&mut Provider)>>();
        let writer = models.clone();
        let id = provider_id.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(change) = jobs.recv().await {
                let result = writer.edit_provider(&id, change).await;
                let alive = this.update(cx, |tab, cx| {
                    tab.error = result.err();
                    tab.revert = tab.look_only && tab.error.is_some();
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            models,
            provider_id,
            temperature,
            max_output,
            params,
            params_shown,
            params_error: None,
            aliases,
            params_dirty: false,
            aliases_dirty: false,
            headers,
            look_only: false,
            revert: false,
            error: None,
            writes,
            _subscriptions: subscriptions,
        }
    }

    fn edit(&mut self, change: impl Fn(&mut Provider) + 'static, cx: &mut Context<Self>) {
        if self.writes.try_send(Box::new(change)).is_err() {
            self.error = Some("The change could not be saved.".into());
            cx.notify();
        }
    }

    fn save_params(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.params_dirty) {
            return;
        }
        let text = self.params.read(cx).value().to_string();
        match fields::parse_params(&text) {
            Ok(map) => {
                self.params_error = None;
                let value = Some(map).filter(|m| !m.is_empty());
                self.edit(move |p| p.custom_params = value.clone(), cx);
            }
            Err(error) => self.params_error = Some(error),
        }
        cx.notify();
    }

    fn save_alias_text(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.aliases_dirty) {
            let text = self.aliases.read(cx).value().to_string();
            self.save_aliases(fields::parse_aliases(&text), cx);
        }
    }

    /// An alias names a model of this provider: what you pick, and the id sent.
    fn save_aliases(
        &mut self,
        aliases: std::collections::BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let models = self.models.clone();
        let provider = self.provider_id.clone();
        cx.spawn(async move |this, cx| {
            let rows: Vec<(String, String, Option<String>)> = models.read(|s| {
                s.models_of(&provider)
                    .into_iter()
                    .map(|m| (m.id.clone(), m.model_key.clone(), m.label.clone()))
                    .collect()
            });
            let mut result = Ok(());
            for (id, key, label) in rows {
                let next = aliases
                    .get(&key)
                    .map(|a| a.trim().to_string())
                    .filter(|a| !a.is_empty());
                if next != label {
                    result = models.edit_model(&id, move |m| m.label = next).await;
                    if result.is_err() {
                        break;
                    }
                }
            }
            let _ = this.update(cx, |tab, cx| {
                tab.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn save_headers(&mut self, cx: &mut Context<Self>) {
        let headers: Map<String, Value> = self
            .headers
            .iter()
            .map(|(k, v)| {
                (
                    k.read(cx).value().trim().to_string(),
                    v.read(cx).value().to_string(),
                )
            })
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k, Value::String(v)))
            .collect();
        let value = Some(headers).filter(|h| !h.is_empty());
        self.edit(move |p| p.custom_headers = value.clone(), cx);
    }

    fn headers_view(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let mut out = div().flex().flex_col().gap(space.s2).child(parts::hint(
            "Extra headers",
            t.color.text_muted,
            cx,
        ));
        for (index, (key, value)) in self.headers.iter().enumerate() {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s1h)
                    .child(ui::field(key).width(theme::MENU_WIDTH * 1.2))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ui::field(value).width(theme::COLUMN_WIDTH)),
                    )
                    .child(
                        ui::icon_button(
                            SharedString::from(format!("header-remove-{index}")),
                            ui::Name::Close,
                            "Remove header",
                            t.control.sm,
                            cx,
                        )
                        .on_click(cx.listener(move |tab, _, _, cx| {
                            if index < tab.headers.len() {
                                tab.headers.remove(index);
                            }
                            tab.save_headers(cx);
                            cx.notify();
                        })),
                    ),
            );
        }
        out.child(div().flex().child(
            ui::button("header-add", "Add header", ui::ButtonKind::Secondary, cx).on_click(cx.listener(
                |tab, _, window, cx| {
                    let key = input(String::new(), "header — e.g. anthropic-beta", window, cx);
                    let value = input(String::new(), "value", window, cx);
                    tab._subscriptions.push(watch_header(&key, window, cx));
                    tab._subscriptions.push(watch_header(&value, window, cx));
                    tab.headers.push((key, value));
                    cx.notify();
                },
            )),
        ))
        .child(parts::muted(
            "Sent with every request to this provider.",
            cx,
        ))
    }

    fn footer(&self, provider: &Provider, cx: &mut Context<Self>) -> AnyElement {
        match provider.id.as_str() {
            "cursor" => parts::muted("Comes with Aurora, so it can't be removed.", cx).into_any_element(),
            _ if !provider.is_custom => parts::muted("Comes with Aurora, so it can't be removed.", cx).into_any_element(),
            _ => {
                let name = provider.display_name().to_string();
                div()
                    .flex()
                    .child(ui::button("delete-provider", "Delete provider", ui::ButtonKind::Danger, cx).on_click(cx.listener(
                        move |_, _, window, cx| {
                            let this = cx.entity().downgrade();
                            ui::confirm(
                                window,
                                cx,
                                ui::Confirm {
                                    title: format!("Delete {name}?").into(),
                                    message: "Its key and models are removed too. Your chats stay.".into(),
                                    action: "Delete provider".into(),
                                    destructive: true,
                                },
                                move |_, cx| {
                                    let _ = this.update(cx, |tab, cx| tab.delete(cx));
                                },
                            );
                        },
                    )))
                    .into_any_element()
            }
        }
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.provider_id.clone();
        cx.spawn(async move |this, cx| {
            let result = models.remove_provider(&id).await;
            let _ = this.update(cx, |tab, cx| {
                match result {
                    Ok(()) => cx.emit(Event::Deleted),
                    Err(error) => tab.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for AdvancedTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (provider, rows) = self.models.read(|s| {
            (
                s.provider(&self.provider_id).cloned(),
                s.models_of(&self.provider_id)
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        });
        let Some(provider) = provider else {
            return div();
        };
        if std::mem::take(&mut self.revert) {
            let shown = |v: Option<String>| v.unwrap_or_default();
            let temperature = shown(provider.default_temperature.map(|v| v.to_string()));
            let max = shown(provider.default_max_tokens.map(|v| v.to_string()));
            self.temperature
                .update(cx, |input, cx| input.set_value(temperature, window, cx));
            self.max_output
                .update(cx, |input, cx| input.set_value(max, window, cx));
        }
        // The Connection tab writes parameters too (the prompt cache length);
        // an older copy here would take that back on the next save.
        let stored = params_text(&provider);
        if !self.params_dirty && stored != self.params_shown {
            self.params_shown = stored.clone();
            self.params
                .update(cx, |input, cx| input.set_value(stored, window, cx));
        }
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let labelled = |label: &'static str, control: AnyElement, hint: &'static str, cx: &App| {
            div()
                .flex()
                .flex_col()
                .gap(space.s1)
                .child(parts::hint(label, color.text_muted, cx))
                .child(control)
                .child(parts::muted(hint, cx))
        };
        let mut body = ui::card(cx).p(space.s4).gap(space.s4).child(
            div()
                .flex()
                .flex_wrap()
                .gap(space.s4)
                .child(labelled(
                    "Default temperature",
                    ui::field(&self.temperature).into_any_element(),
                    "What a model means by \"inherit\". Empty sends none.",
                    cx,
                ))
                .child(labelled(
                    "Default max output",
                    ui::field(&self.max_output).into_any_element(),
                    "Tokens, for models that set no limit of their own.",
                    cx,
                )),
        );
        let params_hint =
            "JSON, added to every request to this provider.";
        let mut params = div()
            .flex()
            .flex_col()
            .gap(space.s1)
            .child(parts::hint(
                "Extra request parameters",
                color.text_muted,
                cx,
            ))
            // A click elsewhere does not take the cursor out of a field, so it
            // is that click that saves.
            .child(
                div()
                    .on_mouse_down_out(cx.listener(|tab, _, _, cx| tab.save_params(cx)))
                    .child(ui::text_area(&self.params).width(theme::COLUMN_WIDTH)),
            );
        params = match &self.params_error {
            Some(error) => params.child(ui::inline_error(error.clone(), cx)),
            None => params.child(parts::muted(params_hint, cx)),
        };
        body = body.child(params).child(labelled(
            "Model aliases",
            div()
                .on_mouse_down_out(cx.listener(|tab, _, _, cx| tab.save_alias_text(cx)))
                .child(ui::text_area(&self.aliases).width(theme::COLUMN_WIDTH))
                .into_any_element(),
            "One per line: model id=name.",
            cx,
        ));
        if wires::offers_tool_images(&provider, &rows) {
            let this = cx.entity().downgrade();
            let switch = ui::switch(
                "tool-images",
                provider.tool_images_in_result,
                "Send screenshots and opened images inside the tool result",
            )
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |tab, cx| {
                    tab.edit(move |p| p.tool_images_in_result = on, cx)
                });
            });
            body = body.child(labelled(
                "Images inside tool results",
                div().flex().child(switch).into_any_element(),
                "Off works everywhere. On, some providers lose the pictures.",
                cx,
            ));
        }
        body = if owns_the_request(&provider) {
            body.child(parts::muted("Aurora sets the address and headers of this provider.", cx))
        } else {
            body.child(self.headers_view(cx))
        };
        body = body.child(self.footer(&provider, cx));
        if let Some(error) = self.error.clone() {
            body = body.child(ui::inline_error(error, cx));
        }
        if self.look_only {
            crate::parts::switched_off(body)
        } else {
            div().child(body)
        }
    }
}
