//! One model in the list (`ModelRow`).

use aurora_theme::{Role, TextRole};
use aurora_models::{reasoning, Model, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::editor::Editor;
use super::{ModelTest, ModelsTab};
use crate::parts;
use crate::wires::{self, Format};

/// The window size on a row's chip: `200K`, `1M`.
pub fn window_chip(tokens: i64) -> String {
    if tokens >= 1_000_000 {
        let m = format!("{:.1}", tokens as f64 / 1_000_000.0);
        format!("{}M", m.strip_suffix(".0").unwrap_or(&m))
    } else {
        format!("{}K", (tokens as f64 / 1000.0).round())
    }
}

/// `Reasoning · high`, `Reasoning · 8k`, or `Reasoning`.
pub fn reasoning_chip(model: &Model) -> Option<String> {
    let r = model.reasoning.as_ref()?;
    Some(match r.kind.as_str() {
        "effort" => format!("Reasoning · {}", r.default_text().unwrap_or_default()),
        "budget" => match r.default.as_ref().and_then(|d| d.as_i64()) {
            Some(n) => format!("Reasoning · {}", reasoning::short_tokens(n)),
            None => "Reasoning".into(),
        },
        _ => "Reasoning".into(),
    })
}

impl ModelsTab {
    pub(super) fn row(
        &mut self,
        provider: &Provider,
        model: &Model,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Before the theme is borrowed: the button listens.
        let test = (!self.look_only).then(|| {
            let models = self.models.clone();
            let id = model.id.clone();
            self.tests
                .entry(id.clone())
                .or_insert_with(|| cx.new(|cx| ModelTest::new(models, id, cx)))
                .clone()
        });
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let border = color.border;
                let (picked, chat_surface, shortlisted, full) = self.models.read(|s| {
            let pick = model.selection();
            (
                s.selected_model == pick,
                s.chat_surface,
                s.shortlist.contains(&pick),
                s.shortlist.len() >= aurora_models::selection::SHORTLIST_MAX,
            )
        });
        let look_only = self.look_only;
        let name = model.display_label();
        let id = model.id.clone();
        let selection = model.selection();

        let mark = div()
            .flex_none()
            .size(space.s3)
            .rounded(t.radius.pill)
            .border(theme::stroke::THICK)
            .border_color(if picked {
                color.accent
            } else {
                color.outline_strong
            })
            .bg(if picked { color.accent } else { color.field });
        let title = div()
            .id(SharedString::from(format!("use-{id}")))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(space.s2)
            .when(!look_only, |d| {
                d.cursor_pointer()
                    .tooltip(ui::tooltip("Use this model"))
                    .on_click(cx.listener({
                        let pick = selection.clone();
                        move |this, _, _, cx| {
                            let pick = pick.clone();
                            this.queue(
                                Box::new(move |models| {
                                    Box::pin(async move { models.set_selected_model(&pick).await })
                                }),
                                cx,
                            );
                        }
                    }))
            })
            // A radio mark reads as something to press; where nothing can be
            // picked, the "Active" badge says which one is.
            .children((!look_only).then_some(mark))
            .child(
                div()
                    .truncate()
                    .text_role(Role::Name, cx)
                                        .child(name.clone()),
            )
            .when(picked, |d| {
                d.child(ui::badge("Active", ui::Tone::Success, cx))
            });

        let mut actions = div().flex().flex_none().items_center().gap(space.s1h);
        if chat_surface && !look_only {
            let pick = selection.clone();
            let tip = if shortlisted {
                "Offered in Aurora Chat's model picker. Click to remove.".to_string()
            } else if full {
                format!(
                    "Aurora Chat holds {} models. Remove one to add this.",
                    aurora_models::selection::SHORTLIST_MAX
                )
            } else {
                "Offer this model in Aurora Chat's model picker".to_string()
            };
            let this = cx.entity().downgrade();
            actions = actions.child(
                div()
                    .id(SharedString::from(format!("chat-{id}")))
                    .tooltip(ui::tooltip(tip))
                    .child(
                        ui::tick_box(
                            SharedString::from(format!("short-{id}")),
                            shortlisted,
                            "Chat",
                        )
                        .disabled(!shortlisted && full)
                        .on_change(move |_, _, cx| {
                            let pick = pick.clone();
                            let _ = this.update(cx, |this, cx| {
                                this.queue(
                                    Box::new(move |models| {
                                        Box::pin(
                                            async move { models.toggle_shortlist(&pick).await },
                                        )
                                    }),
                                    cx,
                                )
                            });
                        }),
                    ),
            );
        }
        let effort = model.reasoning.as_ref().filter(|r| r.kind == "effort");
        if let Some(r) = effort.filter(|_| !look_only) {
            if let Some(levels) = r.levels.clone().filter(|l| !l.is_empty()) {
                let chosen = r
                    .default_text()
                    .or_else(|| levels.last().cloned())
                    .unwrap_or_default();
                let options: Vec<(SharedString, SharedString)> = levels
                    .iter()
                    .map(|l| (l.clone().into(), reasoning::level_label(l).into()))
                    .collect();
                let this = cx.entity().downgrade();
                let row_id = id.clone();
                actions = actions.child(
                    ui::segmented(
                        SharedString::from(format!("level-{id}")),
                        "Reasoning level",
                        options,
                        chosen,
                    )
                    .word_colors(levels.iter().map(|l| {
                        reasoning::effort_step(l).map(|step| t.color.effort[usize::from(step)])
                    }))
                    .on_change(move |level, _, cx| {
                        let row_id = row_id.clone();
                        let level = level.to_string();
                        let _ = this.update(cx, |this, cx| {
                            this.change_row(
                                row_id,
                                move |m| {
                                    if let Some(r) = &mut m.reasoning {
                                        r.default = Some(level.clone().into());
                                    }
                                },
                                cx,
                            )
                        });
                    }),
                );
            }
        }
        if !look_only {
            actions = actions.children(test);
            actions = actions.child(
                ui::icon_button(
                    SharedString::from(format!("edit-{id}")),
                    ui::Name::Sliders,
                    "Edit model",
                    t.control.md,
                    cx,
                )
                .on_click(cx.listener({
                    let model = model.clone();
                    move |this, _, window, cx| {
                        this.editing = Some(Editor::new(model.clone(), window, cx));
                        cx.notify();
                    }
                })),
            );
            actions = actions.child(
            ui::icon_button(SharedString::from(format!("remove-{id}")), ui::Name::Close, "Remove model", t.control.md, cx)
                .on_click(cx.listener({
                    let id = id.clone();
                    let name = name.clone();
                    move |_, _, window, cx| {
                        let id = id.clone();
                        let this = cx.entity().downgrade();
                        ui::confirm(
                            window,
                            cx,
                            ui::Confirm {
                                title: format!("Remove {name}?").into(),
                                message: "Its settings are deleted. Your chats stay.".into(),
                                action: "Remove model".into(),
                                destructive: true,
                            },
                            move |_, cx| {
                                let id = id.clone();
                                let _ = this.update(cx, |this, cx| {
                                    this.queue(
                                        Box::new(move |models| Box::pin(async move { models.delete_model(&id).await })),
                                        cx,
                                    )
                                });
                            },
                        );
                    }
                })),
        );
        }

        let mut chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s2)
            .pl(space.s3 + space.s2)
            .child(parts::muted(model.model_key.clone(), cx));
        if let Some(window) = model.context_window {
            chips = chips.child(parts::muted(format!("· {} ctx", window_chip(window)), cx));
        }
        if let Some(out) = model.price_output_per_mtok {
            let input = model
                .price_cache_miss_per_mtok
                .map_or_else(|| "?".to_string(), |v| v.to_string());
            chips = chips.child(parts::muted(format!("· ${input} / ${out}"), cx));
        }
        let chip = |text: String, cx: &App| ui::badge(text, ui::Tone::Neutral, cx);
        let opencode = wires::is_opencode(provider);
        let provider_format = wires::format_of(provider.provider_type.as_deref());
        if let Some(own) = model.provider_type.as_deref().filter(|_| !opencode) {
            let format = wires::format_of(Some(own));
            if format != provider_format {
                chips = chips.child(chip(format!("{} format", format.label()), cx));
            }
        }
        if model.supports_vision {
            chips = chips.child(chip("Vision".into(), cx));
        }
        if model.supports_tool_stream {
            chips = chips.child(chip("Tools".into(), cx));
        }
        if let Some(text) = reasoning_chip(model) {
            chips = chips.child(chip(text, cx));
        }

        let mut block = div()
            .id(SharedString::from(format!("model-{id}")))
            .flex()
            .flex_col()
            .gap(space.s1h)
            .px(space.s4)
            .py(space.s3)
            .when(index > 0, |d| {
                d.border_t(theme::stroke::HAIRLINE).border_color(border)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s3)
                    .child(title)
                    .child(actions),
            )
            .child(chips);
        if opencode && !look_only {
            let wire = wires::opencode_wire(model).to_string();
            let default = wires::default_opencode_wire(&model.model_key);
            let this = cx.entity().downgrade();
            let row_id = id.clone();
            let mut line = div()
                .flex()
                .items_center()
                .gap(space.s2)
                .pl(space.s3 + space.s2)
                .child(parts::muted("Format", cx))
                .child(
                    ui::segmented(
                        SharedString::from(format!("wire-{id}")),
                        format!("API format for {name}"),
                        [
                            ("opencode-go-chat", "Chat"),
                            ("opencode-go-messages", "Messages"),
                            ("opencode-go", "Responses"),
                        ],
                        wire.clone(),
                    )
                    .on_change(move |next, _, cx| {
                        let next = next.to_string();
                        let row_id = row_id.clone();
                        let _ = this.update(cx, |this, cx| {
                            this.change_row(
                                row_id,
                                move |m| {
                                    m.provider_type = Some(next.clone()).filter(|n| n != default);
                                },
                                cx,
                            )
                        });
                    }),
                );
            if wire != default {
                let label = match default {
                    "opencode-go" => "Responses",
                    "opencode-go-messages" => Format::Messages.label(),
                    _ => "Chat",
                };
                line = line.child(
                    ui::button(
                        SharedString::from(format!("reset-{id}")),
                        format!("Reset to {label}"),
                        ui::ButtonKind::Ghost,
                        cx,
                    )
                    .on_click(cx.listener({
                        let row_id = id.clone();
                        move |this, _, _, cx| {
                            this.change_row(row_id.clone(), |m| m.provider_type = None, cx)
                        }
                    })),
                );
            }
            block = block.child(line);
        }
        block
    }

    /// Changes one row, in order with every other write.
    pub(super) fn change_row(
        &mut self,
        id: String,
        change: impl Fn(&mut Model) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.queue(
            Box::new(move |models| Box::pin(async move { models.edit_model(&id, change).await })),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{reasoning_chip, window_chip};
    use aurora_models::{Model, Reasoning};

    #[test]
    fn chips() {
        assert_eq!(window_chip(1_000_000), "1M");
        assert_eq!(window_chip(1_500_000), "1.5M");
        assert_eq!(window_chip(262_000), "262K");
        let mut model = Model::new("p", "m");
        assert_eq!(reasoning_chip(&model), None);
        model.reasoning = Some(Reasoning {
            kind: "budget".into(),
            default: Some(8000.into()),
            ..Reasoning::default()
        });
        assert_eq!(reasoning_chip(&model).as_deref(), Some("Reasoning · 8k"));
    }
}
