//! One model's own page: identity, limits, pricing, capabilities, reasoning,
//! the gateway's format and extra request fields.

use aurora_models::{Model, Reasoning};
use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::ModelsTab;
use crate::fields;
use crate::models_dev;
use crate::parts;
use crate::wires::{self, Format};

pub(super) const CONTEXT_CHIPS: [i64; 6] =
    [128_000, 200_000, 262_000, 400_000, 1_000_000, 5_000_000];
pub(super) const OUTPUT_CHIPS: [i64; 4] = [16_000, 32_000, 64_000, 128_000];

type Input = Entity<ui::InputState>;

/// Which part of the model a field writes.
#[derive(Clone, Copy, PartialEq)]
enum Field {
    Label,
    Window,
    Output,
    Temperature,
    PriceIn,
    PriceOut,
    PriceCacheRead,
    PriceCacheWrite,
    Levels,
    BudgetMin,
    BudgetMax,
}

const FIELDS: [Field; 11] = [
    Field::Label,
    Field::Window,
    Field::Output,
    Field::Temperature,
    Field::PriceIn,
    Field::PriceOut,
    Field::PriceCacheRead,
    Field::PriceCacheWrite,
    Field::Levels,
    Field::BudgetMin,
    Field::BudgetMax,
];

fn text_of(model: &Model, field: Field) -> String {
    let r = model.reasoning.as_ref();
    let n = |v: Option<i64>| v.map(|v| v.to_string()).unwrap_or_default();
    let f = |v: Option<f64>| v.map(|v| v.to_string()).unwrap_or_default();
    match field {
        Field::Label => model.label.clone().unwrap_or_default(),
        Field::Window => n(model.context_window),
        Field::Output => n(model.max_output_tokens),
        Field::Temperature => f(model.temperature),
        Field::PriceIn => f(model.price_cache_miss_per_mtok),
        Field::PriceOut => f(model.price_output_per_mtok),
        Field::PriceCacheRead => f(model.price_cache_hit_per_mtok),
        Field::PriceCacheWrite => f(model.price_cache_write_per_mtok),
        Field::Levels => r
            .and_then(|r| r.levels.as_ref())
            .map(|l| l.join(", "))
            .unwrap_or_default(),
        Field::BudgetMin => n(r.and_then(|r| r.min)),
        Field::BudgetMax => n(r.and_then(|r| r.max)),
    }
}

/// Writes what was typed into the model.
fn apply(model: &mut Model, field: Field, text: &str) {
    match field {
        Field::Label => model.label = Some(text.to_string()).filter(|s| !s.is_empty()),
        Field::Window => model.context_window = fields::whole(text),
        Field::Output => model.max_output_tokens = fields::whole(text),
        Field::Temperature => model.temperature = fields::number(text),
        Field::PriceIn => model.price_cache_miss_per_mtok = fields::number(text),
        Field::PriceOut => model.price_output_per_mtok = fields::number(text),
        Field::PriceCacheRead => model.price_cache_hit_per_mtok = fields::number(text),
        Field::PriceCacheWrite => model.price_cache_write_per_mtok = fields::number(text),
        Field::Levels => {
            if let Some(r) = &mut model.reasoning {
                let levels = fields::list(text);
                if !r.default_text().is_some_and(|d| levels.contains(&d)) {
                    r.default = levels.last().cloned().map(Into::into);
                }
                r.levels = Some(levels);
            }
        }
        Field::BudgetMin => {
            if let Some(r) = &mut model.reasoning {
                r.min = fields::whole(text);
            }
        }
        Field::BudgetMax => {
            if let Some(r) = &mut model.reasoning {
                r.max = fields::whole(text);
            }
        }
    }
}

/// The reasoning a model gets when its kind is changed. A level name and a
/// token count are never carried across.
pub(super) fn reasoning_of_kind(current: Option<&Reasoning>, kind: &str) -> Option<Reasoning> {
    let keep = |mut r: Reasoning| {
        r.request_mode = current.and_then(|c| c.request_mode.clone());
        r.replay = current.and_then(|c| c.replay.clone());
        r
    };
    match kind {
        "toggle" => Some(keep(Reasoning {
            kind: "toggle".into(),
            default: Some(true.into()),
            ..Reasoning::default()
        })),
        "effort" => {
            let levels = current
                .and_then(|c| c.levels.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| ["low", "medium", "high"].map(String::from).to_vec());
            let carried = current
                .and_then(|c| c.default.as_ref())
                .and_then(|d| d.as_str())
                .map(str::to_string)
                .filter(|d| levels.contains(d))
                .or_else(|| {
                    levels
                        .iter()
                        .find(|l| *l == "medium")
                        .or_else(|| levels.last())
                        .cloned()
                });
            Some(keep(Reasoning {
                kind: "effort".into(),
                levels: Some(levels),
                default: carried.map(Into::into),
                ..Reasoning::default()
            }))
        }
        "budget" => Some(keep(Reasoning {
            kind: "budget".into(),
            min: Some(current.and_then(|c| c.min).unwrap_or(1024)),
            max: Some(current.and_then(|c| c.max).unwrap_or(32_000)),
            default: Some(
                current
                    .and_then(|c| c.default.as_ref())
                    .and_then(|d| d.as_i64())
                    .unwrap_or(8000)
                    .into(),
            ),
            ..Reasoning::default()
        })),
        _ => None,
    }
}

/// `off`, `reasoning_content`, `reasoning` or `auto`, also read from the old
/// place in the extra fields.
pub(super) fn replay_value(model: &Model) -> &'static str {
    let raw = model
        .reasoning
        .as_ref()
        .and_then(|r| r.replay.clone().map(serde_json::Value::from))
        .or_else(|| {
            model
                .extra_body
                .as_ref()
                .and_then(|m| m.get("reasoning_replay"))
                .cloned()
        });
    match raw {
        Some(serde_json::Value::Bool(false)) => "off",
        Some(serde_json::Value::String(s)) => match s.to_lowercase().as_str() {
            "reasoning_content" => "reasoning_content",
            "reasoning" => "reasoning",
            "off" | "none" | "drop" | "false" => "off",
            _ => "auto",
        },
        _ => "auto",
    }
}

pub(super) struct Editor {
    /// Shown at once; each change is also queued to be saved.
    model: Model,
    inputs: Vec<(Field, Input)>,
    extra: Vec<(Input, Input)>,
    budget: Entity<ui::SliderState>,
    price_busy: bool,
    price_note: Option<String>,
    limits_busy: bool,
    limits_note: Option<String>,
    _subscriptions: Vec<Subscription>,
}

fn input(
    value: String,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<ModelsTab>,
) -> Input {
    cx.new(|cx| {
        ui::InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

fn placeholder(field: Field) -> &'static str {
    match field {
        Field::Window | Field::Output => "inherit",
        Field::Temperature => "provider default",
        Field::PriceIn | Field::PriceOut => "—",
        Field::PriceCacheRead | Field::PriceCacheWrite => "= input price",
        Field::Levels => "low, medium, high",
        _ => "",
    }
}

fn budget_bounds(model: &Model) -> (f32, f32, f32) {
    let r = model.reasoning.clone().unwrap_or_default();
    let low = r.min.unwrap_or(1024);
    let min = low.max(1024);
    let max = (low + 1000).max(r.max.or(model.max_output_tokens).unwrap_or(32_000));
    let value = r
        .default
        .as_ref()
        .and_then(|d| d.as_i64())
        .unwrap_or(8000)
        .clamp(min, max.max(min));
    (min as f32, max.max(min) as f32, value as f32)
}

fn watch(
    field: Field,
    state: &Input,
    window: &mut Window,
    cx: &mut Context<ModelsTab>,
) -> Subscription {
    cx.subscribe_in(
        state,
        window,
        move |tab, state, event: &ui::InputEvent, _, cx| {
            if matches!(event, ui::InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                tab.edit(move |m| apply(m, field, &text), cx);
            }
        },
    )
}

fn watch_extra(state: &Input, window: &mut Window, cx: &mut Context<ModelsTab>) -> Subscription {
    cx.subscribe_in(state, window, |tab, _, event: &ui::InputEvent, _, cx| {
        if matches!(event, ui::InputEvent::Change) {
            tab.save_extra(cx);
        }
    })
}

fn budget_slider(
    model: &Model,
    cx: &mut Context<ModelsTab>,
) -> (Entity<ui::SliderState>, Subscription) {
    let (min, max, value) = budget_bounds(model);
    let state = cx.new(|_| {
        ui::SliderState::new()
            .min(min)
            .max(max)
            .step(500.0)
            .default_value(value)
    });
    let watched = cx.subscribe(&state, |tab, _, event: &ui::SliderEvent, cx| {
        let ui::SliderEvent::Change(value) = event else {
            return;
        };
        let tokens = value.end() as i64;
        tab.edit(
            move |m| {
                if let Some(r) = &mut m.reasoning {
                    r.default = Some(tokens.into());
                }
            },
            cx,
        );
    });
    (state, watched)
}

impl Editor {
    pub(super) fn new(model: Model, window: &mut Window, cx: &mut Context<ModelsTab>) -> Self {
        let mut subscriptions = Vec::new();
        let inputs: Vec<(Field, Input)> = FIELDS
            .into_iter()
            .map(|field| {
                let state = input(text_of(&model, field), placeholder(field), window, cx);
                subscriptions.push(watch(field, &state, window, cx));
                (field, state)
            })
            .collect();
        let extra = model
            .extra_body
            .iter()
            .flatten()
            .filter(|(key, _)| key.as_str() != "reasoning_replay")
            .map(|(key, value)| (key.clone(), fields::value_text(value)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(key, value)| {
                let key = input(key, "field — e.g. reasoning_effort", window, cx);
                let value = input(
                    value,
                    "value — e.g. high  or  {\"type\":\"enabled\"}",
                    window,
                    cx,
                );
                subscriptions.push(watch_extra(&key, window, cx));
                subscriptions.push(watch_extra(&value, window, cx));
                (key, value)
            })
            .collect();
        let (budget, watched) = budget_slider(&model, cx);
        subscriptions.push(watched);
        Self {
            model,
            inputs,
            extra,
            budget,
            price_busy: false,
            price_note: None,
            limits_busy: false,
            limits_note: None,
            _subscriptions: subscriptions,
        }
    }

    fn input_of(&self, field: Field) -> &Input {
        // Every field has an input; `FIELDS` lists them all.
        &self
            .inputs
            .iter()
            .find(|(f, _)| *f == field)
            .unwrap_or(&self.inputs[0])
            .1
    }

    /// Shows the model's values again after a change not typed in a field.
    fn refill(&self, only: &[Field], window: &mut Window, cx: &mut Context<ModelsTab>) {
        for field in only {
            let text = text_of(&self.model, *field);
            self.input_of(*field)
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }
}

fn labelled(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .child(parts::hint(label, t.color.text_muted, cx))
        .child(control)
}

fn section(
    title: &'static str,
    meta: Option<String>,
    action: Option<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    let head = div()
        .flex()
        .items_center()
        .gap(t.space.s2)
        .child(
            div()
                .text_role(Role::Strong, cx)
                                .child(title),
        )
        .children(meta.map(|m| parts::hint(m, t.color.text_subtle, cx).text_role(Role::Quiet, cx)))
        .child(div().flex_1())
        .children(action);
    ui::card(cx)
        .p(t.space.s4)
        .gap(t.space.s3)
        .child(head)
        .child(body)
}

fn chip_label(tokens: i64) -> String {
    super::row::window_chip(tokens)
}

fn price_meta(model: &Model) -> String {
    match model.price_output_per_mtok {
        Some(out) => {
            let input = model
                .price_cache_miss_per_mtok
                .map_or_else(|| "?".to_string(), |v| v.to_string());
            format!("${input} / ${out} per 1M")
        }
        None => "not set".into(),
    }
}

impl ModelsTab {
    /// Applies a change to the open model and queues it to be saved.
    fn edit(&mut self, change: impl Fn(&mut Model) + Clone + 'static, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editing else {
            return;
        };
        change(&mut editor.model);
        let id = editor.model.id.clone();
        self.change_row(id, change, cx);
    }

    fn save_extra(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editing else { return };
        let rows: Vec<(String, String)> = editor
            .extra
            .iter()
            .map(|(k, v)| {
                (
                    k.read(cx).value().to_string(),
                    v.read(cx).value().to_string(),
                )
            })
            .collect();
        self.edit(
            move |m| m.extra_body = fields::extra_body(&rows, m.extra_body.as_ref()),
            cx,
        );
    }

    fn set_kind(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kind = kind.to_string();
        self.edit(
            move |m| {
                let next = reasoning_of_kind(m.reasoning.as_ref(), &kind);
                m.supports_thinking = next.is_some();
                m.reasoning = next;
            },
            cx,
        );
        // The fields and the slider belong to the new kind.
        if let Some(model) = self.editing.as_ref().map(|e| e.model.clone()) {
            self.editing = Some(Editor::new(model, window, cx));
        }
        cx.notify();
    }

    fn get_price(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editing else {
            return;
        };
        editor.price_busy = true;
        editor.price_note = None;
        let model = editor.model.clone();
        let host = self.models.host();
        let catalog = self.catalog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = catalog.entries(&*host, true).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let found = answer.map(|list| {
                    models_dev::price(&list, &model.model_key, model.label.as_deref(), Some(&model.provider_id))
                });
                let note = match found {
                    Ok(Some(p)) => {
                        let line = format!("{} ({}).", p.source_line(), p.model_key);
                        // A rate the list does not publish is left as it was.
                        this.edit(
                            move |m| {
                                m.price_cache_miss_per_mtok = Some(p.input);
                                m.price_output_per_mtok = Some(p.output);
                                m.price_cache_hit_per_mtok = p.cache_read.or(m.price_cache_hit_per_mtok);
                                m.price_cache_write_per_mtok = p.cache_write.or(m.price_cache_write_per_mtok);
                            },
                            cx,
                        );
                        line
                    }
                    Ok(None) => "models.dev has no price for this model. Type it in.".into(),
                    Err(error) => format!("Couldn't reach models.dev: {error}"),
                };
                if let Some(editor) = &mut this.editing {
                    editor.price_busy = false;
                    editor.price_note = Some(note);
                    editor.refill(
                        &[Field::PriceIn, Field::PriceOut, Field::PriceCacheRead, Field::PriceCacheWrite],
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn use_published_limits(
        &mut self,
        provider_type: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editing else {
            return;
        };
        editor.limits_busy = true;
        editor.limits_note = None;
        let key = editor.model.model_key.clone();
        let host = self.models.host();
        let catalog = self.catalog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = catalog.entries(&*host, false).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let note = match answer.map(|list| models_dev::lookup(&list, &key, provider_type.as_deref())) {
                    Ok(Some(entry)) if entry.max_output_tokens.is_some() => {
                        this.edit(
                            move |m| {
                                m.context_window = entry.context_window.or(m.context_window);
                                m.max_output_tokens = entry.max_output_tokens;
                            },
                            cx,
                        );
                        None
                    }
                    Ok(_) => Some("No limit found. Type one; 128,000 is a safe start.".to_string()),
                    Err(error) => Some(format!("Couldn't reach models.dev: {error}")),
                };
                if let Some(editor) = &mut this.editing {
                    editor.limits_busy = false;
                    editor.limits_note = note;
                    editor.refill(&[Field::Window, Field::Output], window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn limit_chips(
        &self,
        field: Field,
        label: &'static str,
        values: &'static [i64],
        current: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let gap = t.space.s1;
        let mut row = div().flex().flex_wrap().gap(gap);
        for &tokens in values {
            let kind = if current == Some(tokens) {
                ui::ButtonKind::Secondary
            } else {
                ui::ButtonKind::Ghost
            };
            row = row.child(
                ui::button(
                    SharedString::from(format!("{label}-{tokens}")),
                    chip_label(tokens),
                    kind,
                    cx,
                )
                .tooltip(format!(
                    "Set {label} to {} tokens",
                    crate::format::grouped(tokens)
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit(
                        move |m| {
                            if field == Field::Window {
                                m.context_window = Some(tokens);
                            } else {
                                m.max_output_tokens = Some(tokens);
                            }
                        },
                        cx,
                    );
                    if let Some(editor) = &this.editing {
                        editor.refill(&[field], window, cx);
                    }
                })),
            );
        }
        row
    }

    fn segment(
        &self,
        id: &'static str,
        label: &'static str,
        options: Vec<(&'static str, &'static str)>,
        chosen: &str,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Self, &str, &mut Window, &mut Context<Self>) + 'static,
    ) -> ui::Segmented {
        let this = cx.entity().downgrade();
        ui::segmented(id, label, options, chosen.to_string()).on_change(move |value, window, cx| {
            // Ignored: the tab was closed.
            let _ = this.update(cx, |this, cx| pick(this, &value, window, cx));
        })
    }

    fn reasoning_section(&mut self, model: &Model, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let r = model.reasoning.clone();
        let kind = r.as_ref().map_or("none", |r| r.kind.as_str()).to_string();
        let supported = r
            .as_ref()
            .and_then(|r| r.supported.clone())
            .filter(|s| !s.is_empty());
        let options: Vec<(&str, &str)> = [
            ("none", "None"),
            ("toggle", "Toggle"),
            ("effort", "Effort"),
            ("budget", "Budget"),
        ]
        .into_iter()
        .filter(|(value, _)| {
            *value == "none"
                || *value == kind
                || supported
                    .as_ref()
                    .is_none_or(|s| s.iter().any(|k| k == value))
        })
        .collect();
        let kinds = self.segment(
            "reason-kind",
            "Reasoning type",
            options,
            &kind,
            cx,
            |this, value, window, cx| this.set_kind(value, window, cx),
        );
        let mut body = div().flex().flex_col().gap(space.s3).child(labelled(
            "Kind",
            div().flex().child(kinds),
            cx,
        ));
        let Some(editor) = &self.editing else {
            return section("Reasoning", None, None, body, cx);
        };
        match (kind.as_str(), &r) {
            ("effort", Some(r)) => {
                let this = cx.entity().downgrade();
                let always = ui::switch(
                    "always-reasons",
                    r.toggleable == Some(false),
                    "This model always reasons and cannot be stopped",
                )
                .on_change(move |on, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.edit(
                            move |m| {
                                if let Some(r) = &mut m.reasoning {
                                    r.toggleable = Some(!on);
                                }
                            },
                            cx,
                        )
                    });
                });
                body = body
                    .child(labelled(
                        "Levels (comma-separated)",
                        ui::field(editor.input_of(Field::Levels)).width(theme::MENU_WIDTH * 2.0),
                        cx,
                    ))
                    .child(labelled("Always reasons", div().flex().child(always), cx))
                    .child(parts::muted(
                        "For a model that cannot stop thinking.",
                        cx,
                    ));
            }
            ("budget", Some(r)) => {
                let budget = r.default.as_ref().and_then(|d| d.as_i64()).unwrap_or(8000);
                body = body
                    .child(labelled(
                        "Default budget",
                        ui::slider(&editor.budget, "Default thinking budget", crate::format::grouped(budget)),
                        cx,
                    ))
                    .child(parts::muted(
                        "How long it may think. New chats start with this.",
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(space.s3)
                            .child(labelled("Min budget", ui::field(editor.input_of(Field::BudgetMin)), cx))
                            .child(labelled("Max budget", ui::field(editor.input_of(Field::BudgetMax)), cx)),
                    );
            }
            _ => {}
        }
        section("Reasoning", None, None, body, cx)
    }

    /// The two settings that say how this gateway spells the reasoning fields.
    fn wire_section(
        &mut self,
        model: &Model,
        format: Format,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let r = model.reasoning.as_ref()?;
        let modes: Vec<(&str, &str)> = match format {
            Format::Messages => vec![
                ("auto", "Auto"),
                ("anthropic-adaptive", "Adaptive"),
                ("anthropic-budget", "Token budget"),
            ],
            Format::Chat => vec![
                ("auto", "Auto"),
                ("openai-effort", "Effort field"),
                ("openai-thinking", "Thinking object"),
            ],
            _ => return None,
        };
        let request = r.request_mode.clone().unwrap_or_else(|| "auto".into());
        let replay = replay_value(model);
        let overridden = request != "auto" || replay != "auto";
        let t = theme::get(cx);
        let space = t.space;
        let mode = self.segment(
            "request-mode",
            "Reasoning request format",
            modes,
            &request,
            cx,
            |this, value, _, cx| {
                let value = value.to_string();
                this.edit(
                    move |m| {
                        if let Some(r) = &mut m.reasoning {
                            r.request_mode = Some(value.clone()).filter(|v| v != "auto");
                        }
                    },
                    cx,
                )
            },
        );
        let help = if format == Format::Messages {
            "Adaptive for newer models, Token budget for older ones."
        } else {
            "Change it only if the provider's docs say so."
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(space.s3)
            .child(labelled("Reasoning request", div().flex().child(mode), cx))
            .child(parts::muted(help, cx));
        if format == Format::Chat {
            let replay_row = self.segment(
                "replay",
                "Thinking replay",
                vec![
                    ("auto", "Auto"),
                    ("reasoning_content", "reasoning_content"),
                    ("reasoning", "reasoning"),
                    ("off", "Off"),
                ],
                replay,
                cx,
                |this, value, _, cx| {
                    let value = value.to_string();
                    this.edit(
                        move |m| {
                            if let Some(r) = &mut m.reasoning {
                                r.replay = Some(value.clone()).filter(|v| v != "auto");
                            }
                            if let Some(extra) = &mut m.extra_body {
                                extra.remove("reasoning_replay");
                                if extra.is_empty() {
                                    m.extra_body = None;
                                }
                            }
                        },
                        cx,
                    )
                },
            );
            body = body
                .child(labelled("Thinking replay", div().flex().child(replay_row), cx))
                .child(parts::muted(
                    "Sends the model its earlier thinking. Auto fits most.",
                    cx,
                ));
        }
        Some(section(
            "Gateway wire format",
            overridden.then(|| "overridden".to_string()),
            None,
            body,
            cx,
        ))
    }

    fn extra_section(&mut self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let Some(editor) = &self.editing else {
            return div();
        };
        let mut body = div().flex().flex_col().gap(space.s2);
        for (index, (key, value)) in editor.extra.iter().enumerate() {
            body = body.child(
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
                            SharedString::from(format!("extra-remove-{index}")),
                            ui::Name::Close,
                            "Remove field",
                            t.control.sm,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = &mut this.editing {
                                if index < editor.extra.len() {
                                    editor.extra.remove(index);
                                }
                            }
                            this.save_extra(cx);
                        })),
                    ),
            );
        }
        body = body
            .child(div().flex().child(
                ui::button("extra-add", "Add field", ui::ButtonKind::Secondary, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        let key = input(String::new(), "field — e.g. reasoning_effort", window, cx);
                        let value = input(String::new(), "value — e.g. high  or  {\"type\":\"enabled\"}", window, cx);
                        let watched = [watch_extra(&key, window, cx), watch_extra(&value, window, cx)];
                        if let Some(editor) = &mut this.editing {
                            editor._subscriptions.extend(watched);
                            editor.extra.push((key, value));
                        }
                        cx.notify();
                    },
                )),
            ))
            .child(parts::muted(
                "Extra fields sent with every request to this model.",
                cx,
            ));
        section("Request body", None, None, body, cx)
    }

    pub(super) fn editor_page(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
                let Some(model) = self.editing.as_ref().map(|e| e.model.clone()) else {
            return div();
        };
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return div();
        };
        let crumbs = div()
            .flex()
            .items_center()
            .gap(space.s1h)
            .child(
                ui::button("to-models", "Models", ui::ButtonKind::Ghost, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.editing = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                ui::icon(ui::Name::ChevronRight)
                    .size(theme::icon::SM)
                    .text_color(color.text_subtle),
            )
            .child(div().text_role(Role::Name, cx).child(model.display_label()))
            .child(div().flex_1())
            .child(
                ui::button("done", "Done", ui::ButtonKind::Secondary, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.editing = None;
                        cx.notify();
                    },
                )),
            );

        let opencode = wires::is_opencode(&provider);
        let mut identity = div().flex().flex_col().gap(space.s3);
        let Some(editor) = &self.editing else {
            return div();
        };
        identity = identity.child(labelled(
            "Display name",
            ui::field(editor.input_of(Field::Label)).width(theme::MENU_WIDTH * 2.0),
            cx,
        ));
        let price_busy = editor.price_busy;
        let price_note = editor.price_note.clone();
        let limits_busy = editor.limits_busy;
        let limits_note = editor.limits_note.clone();
        let window_input = editor.input_of(Field::Window).clone();
        let output_input = editor.input_of(Field::Output).clone();
        let temperature_input = editor.input_of(Field::Temperature).clone();
        let prices = [
            (
                "Input price · per 1M",
                editor.input_of(Field::PriceIn).clone(),
            ),
            (
                "Output price · per 1M",
                editor.input_of(Field::PriceOut).clone(),
            ),
            (
                "Cached input · per 1M",
                editor.input_of(Field::PriceCacheRead).clone(),
            ),
            (
                "Cache write · per 1M",
                editor.input_of(Field::PriceCacheWrite).clone(),
            ),
        ];
        if !opencode && !wires::has_pinned_wire(provider.provider_type.as_deref()) {
            let chosen = model
                .provider_type
                .as_deref()
                .map_or("inherit", |t| wires::format_of(Some(t)).key());
            let format = self.segment(
                "api-format",
                "API format",
                vec![
                    ("inherit", "Provider default"),
                    ("chat", "Chat"),
                    ("responses", "Responses"),
                    ("messages", "Messages"),
                ],
                chosen,
                cx,
                |this, value, _, cx| {
                    let owner = this.models.read(|s| {
                        s.provider(&this.provider_id)
                            .and_then(|p| p.provider_type.clone())
                    });
                    let next = match value {
                        "chat" => Some(Format::Chat),
                        "responses" => Some(Format::Responses),
                        "messages" => Some(Format::Messages),
                        _ => None,
                    }
                    .map(|f| wires::type_for_format(owner.as_deref(), f));
                    this.edit(move |m| m.provider_type = next.clone(), cx)
                },
            );
            identity = identity.child(labelled("API format", div().flex().child(format), cx)).child(parts::muted(
                "For this model only.",
                cx,
            ));
        }

        let too_big =
            matches!((model.context_window, model.max_output_tokens), (Some(w), Some(o)) if o >= w);
        let window_column = div()
            .flex()
            .flex_col()
            .gap(space.s1h)
            .child(labelled("Context window", ui::field(&window_input), cx))
            .child(self.limit_chips(
                Field::Window,
                "context window",
                &CONTEXT_CHIPS,
                model.context_window,
                cx,
            ));
        let output_column = div()
            .flex()
            .flex_col()
            .gap(space.s1h)
            .child(labelled("Max output", ui::field(&output_input), cx))
            .child(self.limit_chips(
                Field::Output,
                "max output",
                &OUTPUT_CHIPS,
                model.max_output_tokens,
                cx,
            ));
        let temperature_hint = match provider.default_temperature {
            Some(t) => format!("Temperature · empty inherits {t}"),
            None => "Temperature".to_string(),
        };
        let mut limits = div().flex().flex_col().gap(space.s3).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(space.s4)
                .child(window_column)
                .child(output_column),
        );
        if too_big {
            let mut warning = div().flex().flex_col().gap(space.s1h).child(ui::inline_error(
                "Max output is larger than the context window, so requests fail.",
                cx,
            ));
            if self.catalog_offered {
                let kind = provider.provider_type.clone();
                warning = warning.child(
                    div().flex().child(
                        ui::button(
                            "published-limits",
                            if limits_busy {
                                "Checking…"
                            } else {
                                "Use published limits"
                            },
                            ui::ButtonKind::Secondary,
                            cx,
                        )
                        .disabled(limits_busy)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.use_published_limits(kind.clone(), window, cx)
                            },
                        )),
                    ),
                );
            }
            limits = limits.child(warning);
        }
        if let Some(note) = limits_note {
            limits = limits.child(parts::muted(note, cx));
        }
        limits = limits
            .child(labelled(temperature_hint, ui::field(&temperature_input), cx))
            .child(parts::muted(
                "Empty lets the provider choose. Not used while it thinks.",
                cx,
            ));

        let get_price = self.catalog_offered.then(|| {
            ui::button("get-price", if price_busy { "Looking up…" } else { "Get price" }, ui::ButtonKind::Secondary, cx)
                .disabled(price_busy)
                .tooltip(ui::tooltip_lines("Fills in the price from models.dev"))
                .on_click(cx.listener(|this, _, window, cx| this.get_price(window, cx)))
                .into_any_element()
        });
        let pricing = div()
            .flex()
            .flex_col()
            .gap(space.s3)
            .when_some(price_note, |d, note| d.child(parts::muted(note, cx)))
            .child(
                div().flex().flex_wrap().gap(space.s3).children(
                    prices
                        .iter()
                        .map(|(label, state)| labelled(*label, ui::field(state), cx)),
                ),
            );

        let vision = {
            let this = cx.entity().downgrade();
            ui::tick_box("cap-vision", model.supports_vision, "Vision").on_change(
                move |on, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.edit(move |m| m.supports_vision = on, cx)
                    });
                },
            )
        };
        let tools = {
            let this = cx.entity().downgrade();
            ui::tick_box("cap-tools", model.supports_tool_stream, "Tools").on_change(
                move |on, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.edit(move |m| m.supports_tool_stream = on, cx)
                    });
                },
            )
        };
        let capabilities = div().flex().gap(space.s4).child(vision).child(tools);

        let format = wires::model_format(&provider, &model);
        let reasoning_card = self.reasoning_section(&model, cx);
        let wire_card = self.wire_section(&model, format, cx);
        let extra_card = self.extra_section(cx);
        div()
            .flex()
            .flex_col()
            .gap(space.s4)
            .child(crumbs)
            .child(section("Identity", None, None, identity, cx))
            .child(section("Limits", None, None, limits, cx))
            .child(section(
                "Pricing",
                Some(price_meta(&model)),
                get_price,
                pricing,
                cx,
            ))
            .child(section("Capabilities", None, None, capabilities, cx))
            .child(reasoning_card)
            .children(wire_card)
            .child(extra_card)
    }
}

#[cfg(test)]
mod tests {
    use super::{reasoning_of_kind, replay_value};
    use aurora_models::{Model, Reasoning};
    use serde_json::json;

    #[test]
    fn changing_the_kind_never_carries_the_wrong_shape() {
        let budget = Reasoning {
            kind: "budget".into(),
            default: Some(json!(8000)),
            ..Reasoning::default()
        };
        let effort = reasoning_of_kind(Some(&budget), "effort").expect("effort");
        assert_eq!(effort.default, Some(json!("medium")));
        let back = reasoning_of_kind(Some(&effort), "budget").expect("budget");
        assert_eq!(back.default, Some(json!(8000)));
        assert_eq!(reasoning_of_kind(Some(&effort), "none"), None);
    }

    #[test]
    fn replay_reads_both_places() {
        let mut model = Model::new("p", "m");
        assert_eq!(replay_value(&model), "auto");
        model.extra_body = json!({"reasoning_replay": false}).as_object().cloned();
        assert_eq!(replay_value(&model), "off");
        model.reasoning = Some(Reasoning {
            replay: Some("Reasoning".into()),
            ..Reasoning::default()
        });
        assert_eq!(replay_value(&model), "reasoning");
    }
}
