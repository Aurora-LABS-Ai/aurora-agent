//! A picture provider's models: the list, and one row's own fields.

use aurora_models::images::{ImageModel, ImageProvider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{labelled, sizes, ImagePage};
use crate::parts;

/// The open row's text fields.
pub(super) struct Editor {
    model: String,
    label: Entity<ui::InputState>,
    price: Entity<ui::InputState>,
    size: Entity<ui::InputState>,
    _subscriptions: [Subscription; 3],
}

impl ImagePage {
    pub(super) fn add_model(&mut self, key: String, cx: &mut Context<Self>) {
        let key = key.trim().to_string();
        if key.is_empty() {
            return;
        }
        self.edit(
            move |p| {
                let id = format!("{}:{key}", p.id);
                if !p.models.iter().any(|m| m.id == id) {
                    p.models.push(ImageModel {
                        id,
                        provider_id: p.id.clone(),
                        model_key: key,
                        ..ImageModel::default()
                    });
                }
            },
            cx,
        );
    }

    pub(super) fn add_typed_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_model.read(cx).value().to_string();
        self.new_model
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.add_model(typed, cx);
    }

    fn edit_model(
        &mut self,
        model: String,
        change: impl FnOnce(&mut ImageModel) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.edit(
            move |p| {
                if let Some(m) = p.models.iter_mut().find(|m| m.id == model) {
                    change(m);
                }
            },
            cx,
        );
    }

    fn open_model(&mut self, model: &ImageModel, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_some_and(|e| e.model == model.id) {
            self.editing = None;
            cx.notify();
            return;
        }
        let mut input = |value: String, placeholder: &'static str| {
            cx.new(|cx| {
                ui::InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let label = input(model.label.clone().unwrap_or_default(), "Shown name");
        let price = input(
            model
                .price_per_image
                .map(|p| p.to_string())
                .unwrap_or_default(),
            "—",
        );
        let size = input(String::new(), "Custom, e.g. 1280x720");
        let subscriptions = [
            cx.subscribe(&label, |page, input, event: &ui::InputEvent, cx| {
                if matches!(
                    event,
                    ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }
                ) {
                    let typed = input.read(cx).value().trim().to_string();
                    if let Some(model) = page.editing.as_ref().map(|e| e.model.clone()) {
                        page.edit_model(
                            model,
                            |m| m.label = Some(typed).filter(|t| !t.is_empty()),
                            cx,
                        );
                    }
                }
            }),
            cx.subscribe(&price, |page, input, event: &ui::InputEvent, cx| {
                if matches!(
                    event,
                    ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }
                ) {
                    let price = crate::fields::number(&input.read(cx).value());
                    if let Some(model) = page.editing.as_ref().map(|e| e.model.clone()) {
                        page.edit_model(model, move |m| m.price_per_image = price, cx);
                    }
                }
            }),
            cx.subscribe_in(
                &size,
                window,
                |page, _, event: &ui::InputEvent, window, cx| match event {
                    ui::InputEvent::PressEnter { .. } => page.add_typed_size(window, cx),
                    ui::InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
        ];
        self.editing = Some(Editor {
            model: model.id.clone(),
            label,
            price,
            size,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn add_size(&mut self, model: String, size: String, cx: &mut Context<Self>) {
        self.edit_model(
            model,
            move |m| {
                let mut all = m.sizes.take().unwrap_or_default();
                sizes::add(&mut all, &mut m.default_size, &size);
                m.sizes = Some(all);
            },
            cx,
        );
    }

    fn add_typed_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editing else { return };
        let (model, input) = (editor.model.clone(), editor.size.clone());
        let Some(size) = sizes::normalize(&input.read(cx).value()) else {
            return;
        };
        input.update(cx, |input, cx| input.set_value("", window, cx));
        self.add_size(model, size, cx);
    }

    fn ask_remove(&mut self, model: &ImageModel, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let id = model.id.clone();
        let name = model
            .label
            .clone()
            .unwrap_or_else(|| model.model_key.clone());
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Remove {name}?").into(),
                message: "Its settings are deleted. Your pictures stay.".into(),
                action: "Remove model".into(),
                destructive: true,
            },
            move |_, cx| {
                let id = id.clone();
                let _ = this.update(cx, |page, cx| {
                    page.editing = None;
                    page.edit(move |p| p.models.retain(|m| m.id != id), cx);
                });
            },
        );
    }

    pub(super) fn model_list(&self, row: &ImageProvider, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (space, color, size) = (t.space, t.color, t.control.sm);
        let mut out = div()
            .flex()
            .flex_col()
            .gap(space.s2)
            .child(div().child(format!("Image models {}", row.models.len())));
        if row.models.is_empty() {
            out = out.child(parts::muted("No models yet: add one below.", cx));
        }
        for (index, model) in row.models.iter().enumerate() {
            let mut chips = vec![model.model_key.clone()];
            if model.can_edit {
                chips.push(if row.api_format == "minimax-native" {
                    "Portrait reference".into()
                } else {
                    "Can edit".into()
                });
            }
            chips.extend(model.default_size.clone());
            chips.extend(model.price_per_image.map(|p| format!("${p} a picture")));
            let edit = model.clone();
            let remove = model.clone();
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .py(space.s1)
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div().truncate().child(
                                    model
                                        .label
                                        .clone()
                                        .unwrap_or_else(|| model.model_key.clone()),
                                ),
                            )
                            .child(parts::muted(chips.join(" · "), cx)),
                    )
                    .children((!self.look_only).then(|| {
                        ui::icon_button(
                            ("image-model-fields", index),
                            ui::Name::Sliders,
                            "Model fields",
                            size,
                            cx,
                        )
                        .on_click(cx.listener(
                            move |page, _, window, cx| page.open_model(&edit, window, cx),
                        ))
                    }))
                    .children((!self.look_only).then(|| {
                        ui::icon_button(
                            ("image-model-remove", index),
                            ui::Name::Close,
                            "Remove model",
                            size,
                            cx,
                        )
                        .on_click(cx.listener(
                            move |page, _, window, cx| page.ask_remove(&remove, window, cx),
                        ))
                    })),
            );
            if let Some(editor) = self.editing.as_ref().filter(|e| e.model == model.id) {
                out = out.child(self.model_fields(row, model, editor, cx));
            }
        }
        if self.look_only {
            return out;
        }
        let empty = self.new_model.read(cx).value().trim().is_empty();
        out.child(
            div()
                .flex()
                .gap(space.s2)
                .child(ui::field(&self.new_model).width(theme::COLUMN_WIDTH * 0.6))
                .child(
                    ui::button("image-model-add", "Add", ui::ButtonKind::Secondary, cx)
                        .disabled(empty)
                        .on_click(
                            cx.listener(|page, _, window, cx| page.add_typed_model(window, cx)),
                        ),
                ),
        )
    }

    fn model_fields(
        &self,
        row: &ImageProvider,
        model: &ImageModel,
        editor: &Editor,
        cx: &mut Context<Self>,
    ) -> Div {
        let space = theme::get(cx).space;
        let listed = model.sizes.clone().unwrap_or_default();
        let width = theme::COLUMN_WIDTH * 0.6;

        let mut picked = div().flex().flex_col().items_start().gap(space.s1h);
        if listed.is_empty() {
            picked = picked.child(parts::muted(
                "None yet, so the provider picks the size.",
                cx,
            ));
        }
        for (index, size) in listed.iter().enumerate() {
            let default = model.default_size.as_deref() == Some(size);
            let words = [size.clone(), sizes::ratio(size)].join("  ");
            let (id, value) = (model.id.clone(), size.clone());
            let (gone_id, gone) = (model.id.clone(), size.clone());
            let control = theme::get(cx).control.sm;
            picked = picked.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .child(
                        ui::button(("image-size", index), words, ui::ButtonKind::Ghost, cx)
                            .on_click(cx.listener(move |page, _, _, cx| {
                                let value = value.clone();
                                page.edit_model(
                                    id.clone(),
                                    move |m| m.default_size = Some(value),
                                    cx,
                                )
                            })),
                    )
                    .when(default, |d| {
                        d.child(ui::badge("Default", ui::Tone::Neutral, cx))
                    })
                    .child(
                        ui::icon_button(
                            ("image-size-remove", index),
                            ui::Name::Close,
                            "Remove this size",
                            control,
                            cx,
                        )
                        .on_click(cx.listener(move |page, _, _, cx| {
                            let gone = gone.clone();
                            page.edit_model(
                                gone_id.clone(),
                                move |m| {
                                    let mut all = m.sizes.take().unwrap_or_default();
                                    sizes::remove(&mut all, &mut m.default_size, &gone);
                                    m.sizes = Some(all);
                                },
                                cx,
                            )
                        })),
                    ),
            );
        }
        let mut presets = div().flex().flex_wrap().gap(space.s1h);
        for (index, preset) in sizes::PRESETS.iter().enumerate() {
            if listed.iter().any(|s| s == preset) {
                continue;
            }
            let id = model.id.clone();
            presets = presets.child(
                ui::button(
                    ("image-preset", index),
                    format!("+ {preset}"),
                    ui::ButtonKind::Ghost,
                    cx,
                )
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.add_size(id.clone(), preset.to_string(), cx)
                })),
            );
        }
        let draft = editor.size.read(cx).value().trim().to_string();
        let tidy = sizes::normalize(&draft);
        let duplicate = tidy.as_ref().is_some_and(|s| listed.contains(s));
        let warning = if duplicate {
            tidy.clone().map(|s| format!("{s} is already listed."))
        } else if !draft.is_empty() && tidy.is_none() {
            Some("Write it as WIDTHxHEIGHT, e.g. 1280x720, or auto.".to_string())
        } else {
            None
        };
        let custom = div()
            .flex()
            .gap(space.s2)
            .child(ui::field(&editor.size).width(width))
            .child(
                ui::button("image-size-add", "Add", ui::ButtonKind::Secondary, cx)
                    .disabled(tidy.is_none() || duplicate)
                    .on_click(cx.listener(|page, _, window, cx| page.add_typed_size(window, cx))),
            );

        let can_edit_here = row.edit_url().is_some();
        let toggle_words = if row.api_format == "minimax-native" {
            "Can use a portrait reference"
        } else {
            "Can edit an existing image"
        };
        let id = model.id.clone();
        let this = cx.entity().downgrade();
        let mut toggle = div()
            .flex()
            .items_center()
            .gap(space.s3)
            .child(if can_edit_here {
                toggle_words.to_string()
            } else {
                format!("{toggle_words}: this provider has no edit endpoint")
            });
        // Nothing to switch without an edit endpoint.
        if can_edit_here {
            toggle = toggle.child(
                ui::switch("image-can-edit", model.can_edit, toggle_words).on_change(
                    move |on, _, cx| {
                        let id = id.clone();
                        let _ = this.update(cx, |page, cx| {
                            page.edit_model(id, move |m| m.can_edit = on, cx)
                        });
                    },
                ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(space.s3)
            .pl(space.s4)
            .pb(space.s2)
            .child(labelled(
                "Name",
                ui::field(&editor.label).width(width),
                String::new(),
                cx,
            ))
            .child(labelled(
                "Sizes",
                picked,
                "Press a size to make it the default.".into(),
                cx,
            ))
            .child(presets)
            .child(custom)
            .children(warning.map(|w| parts::muted(w, cx)))
            .child(labelled(
                "Price per image",
                ui::field(&editor.price).width(width * 0.5),
                "Leave blank if you do not know it.".into(),
                cx,
            ))
            .child(toggle)
    }
}
