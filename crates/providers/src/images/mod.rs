//! A picture provider's own page (`ImageProvidersSection.tsx`).

mod models;
mod probe;
pub mod sizes;
mod video;

use aurora_theme::{Role, TextRole};
use std::sync::Arc;

use aurora_models::images::{self, ImageProvider};
use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::parts;
use crate::picker::{picker, Picker};

/// The page was asked to close: its provider is gone.
pub struct Deleted;

/// Which stored value a text field shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    BaseUrl,
    Key,
    GenerationPath,
    EditPath,
    DrawingModel,
}

impl Field {
    fn read(self, p: &ImageProvider) -> String {
        match self {
            Field::Name => p.name.clone(),
            Field::BaseUrl => p.base_url.clone(),
            Field::Key => p.api_key.clone().unwrap_or_default(),
            Field::GenerationPath => p.generation_path.clone().unwrap_or_default(),
            Field::EditPath => p.edit_path.clone().unwrap_or_default(),
            Field::DrawingModel => p.carrier_model.clone().unwrap_or_default(),
        }
    }

    fn write(self, p: &mut ImageProvider, value: String) {
        match self {
            Field::Name => p.name = value,
            Field::BaseUrl => p.base_url = value,
            Field::Key => p.api_key = Some(value),
            Field::GenerationPath => p.generation_path = Some(value),
            // Empty here means "cannot edit", which is kept as said.
            Field::EditPath => p.edit_path = Some(value),
            Field::DrawingModel => p.carrier_model = Some(value),
        }
    }
}

pub struct ImagePage {
    models: Arc<Models>,
    pub(crate) id: String,
    /// The window refuses changes: nothing that would make one is offered.
    pub(crate) look_only: bool,
    fields: Vec<(Field, Entity<ui::InputState>)>,
    format: Option<Picker>,
    shape: Option<Picker>,
    quality: Option<Picker>,
    background: Option<Picker>,
    file_type: Option<Picker>,
    probe: probe::Probe,
    videos: video::Catalog,
    new_model: Entity<ui::InputState>,
    editing: Option<models::Editor>,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Deleted> for ImagePage {}

impl ImagePage {
    pub fn new(
        models: Arc<Models>,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let row = models
            .read(|s| s.images.iter().find(|p| p.id == id).cloned())
            .unwrap_or_default();
        let (generation, edit) = images::default_paths(&row.api_format);
        let mut subscriptions = Vec::new();
        let fields = [
            (Field::Name, "Name".to_string()),
            (Field::BaseUrl, "https://api.example.com/v1".into()),
            (Field::Key, "sk-…".into()),
            (Field::GenerationPath, generation),
            (Field::EditPath, edit),
            (
                Field::DrawingModel,
                images::CODEX_DEFAULT_CARRIER_MODEL.into(),
            ),
        ]
        .into_iter()
        .map(|(field, placeholder)| {
            let value = field.read(&row);
            let input = cx.new(|cx| {
                ui::InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(field == Field::Key)
                    .default_value(value)
            });
            // Saved when the field is left, not on every letter.
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |page, input, event: &ui::InputEvent, window, cx| {
                    if matches!(
                        event,
                        ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }
                    ) {
                        page.save_field(field, input.clone(), window, cx);
                    }
                },
            ));
            (field, input)
        })
        .collect();
        let new_model = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Image model ID"));
        subscriptions.push(cx.subscribe_in(
            &new_model,
            window,
            |page, _, event: &ui::InputEvent, window, cx| match event {
                ui::InputEvent::PressEnter { .. } => page.add_typed_model(window, cx),
                ui::InputEvent::Change => cx.notify(),
                _ => {}
            },
        ));
        Self {
            models,
            id,
            look_only: false,
            fields,
            format: None,
            shape: None,
            quality: None,
            background: None,
            file_type: None,
            probe: probe::Probe::Idle,
            videos: video::Catalog::default(),
            new_model,
            editing: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn row(&self) -> Option<ImageProvider> {
        self.models
            .read(|s| s.images.iter().find(|p| p.id == self.id).cloned())
    }

    /// Changes this provider on top of what is saved now.
    fn edit(&mut self, change: impl FnOnce(&mut ImageProvider) + 'static, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.id.clone();
        cx.spawn(async move |this, cx| {
            let saved = models
                .edit_images(move |rows| {
                    if let Some(row) = rows.iter_mut().find(|p| p.id == id) {
                        change(row);
                    }
                })
                .await;
            let _ = this.update(cx, |page, cx| {
                page.error = saved.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn save_field(
        &mut self,
        field: Field,
        input: Entity<ui::InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = input.read(cx).value().to_string();
        let Some(row) = self.row() else { return };
        if typed == field.read(&row) {
            return;
        }
        let models = self.models.clone();
        let id = self.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = models
                .edit_images(move |rows| {
                    if let Some(row) = rows.iter_mut().find(|p| p.id == id) {
                        field.write(row, typed);
                    }
                })
                .await;
            let _ = this.update_in(cx, |page, window, cx| {
                // Refused: the field shows what is saved, not what was typed.
                if saved.is_err() {
                    let kept = page.row().map(|r| field.read(&r)).unwrap_or_default();
                    input.update(cx, |input, cx| input.set_value(kept, window, cx));
                }
                page.error = saved.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn input(&self, field: Field) -> &Entity<ui::InputState> {
        let (_, input) = self
            .fields
            .iter()
            .find(|(f, _)| *f == field)
            .expect("every field has an input");
        input
    }

    fn set_picture_default(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        self.edit(
            move |row| {
                let mut all = row.picture_defaults.take().unwrap_or_else(|| json!({}));
                if let Some(all) = all.as_object_mut() {
                    if value.is_empty() {
                        all.remove(key);
                    } else {
                        all.insert(key.into(), Value::String(value));
                    }
                }
                row.picture_defaults = all
                    .as_object()
                    .is_some_and(|o| !o.is_empty())
                    .then_some(all);
            },
            cx,
        );
    }

    fn ask_delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Delete {name}?").into(),
                message: "Its key and models are deleted. Your pictures stay.".into(),
                action: "Delete provider".into(),
                destructive: true,
            },
            move |_, cx| {
                let _ = this.update(cx, |page, cx| page.delete(cx));
            },
        );
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.id.clone();
        cx.spawn(async move |this, cx| {
            let done = models
                .edit_images(move |rows| rows.retain(|p| p.id != id || p.built_in))
                .await;
            let _ = this.update(cx, |page, cx| match done {
                Ok(()) => cx.emit(Deleted),
                Err(e) => {
                    page.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// A label, its control, and a line saying what it is for.
fn labelled(label: &'static str, control: impl IntoElement, hint: String, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(t.space.s1h)
        .child(div().text_role(Role::Name, cx).child(label))
        .child(control)
        .when(!hint.is_empty(), |d| d.child(parts::muted(hint, cx)))
}

fn choices(pairs: &[(&str, &str)]) -> Vec<ui::Choice> {
    pairs
        .iter()
        .map(|(value, label)| ui::Choice::new(value.to_string(), label.to_string()))
        .collect()
}

impl Render for ImagePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(row) = self.row() else {
            return div();
        };
        let space = theme::get(cx).space;
        let format = row.api_format.clone();
        let width = theme::COLUMN_WIDTH;
        let text = |page: &Self, field| ui::field(page.input(field)).width(width);
        let mut fields = div().flex().flex_col().gap(space.s4).child(labelled(
            "Name",
            text(self, Field::Name),
            String::new(),
            cx,
        ));
        if images::format_uses_key(&format) {
            let key_label = if format == "minimax-native" {
                "Subscription Key or API key"
            } else {
                "API key"
            };
            let mut offered: Vec<(&str, &str)> = images::FORMATS
                .iter()
                .filter(|f| **f != "openai-api")
                .map(|f| (*f, images::format_label(f)))
                .collect();
            // A row already on it still says so.
            if !offered.iter().any(|(value, _)| *value == format) {
                offered.push((&format, images::format_label(&format)));
            }
            let format_picker = picker(
                &mut self.format,
                choices(&offered),
                format.clone(),
                |page: &mut Self, value, _, cx| page.edit(move |p| p.api_format = value, cx),
                window,
                cx,
            );
            let shape = picker(
                &mut self.shape,
                choices(&[
                    ("", "Whatever it sends"),
                    ("url", "Ask for a URL"),
                    ("b64_json", "Ask for base64"),
                ]),
                row.request_format.clone().unwrap_or_default(),
                |page: &mut Self, value, _, cx| {
                    page.edit(
                        move |p| p.request_format = Some(value).filter(|v| !v.is_empty()),
                        cx,
                    )
                },
                window,
                cx,
            );
            let edit_hint = row
                .edit_url()
                .unwrap_or_else(|| "Empty: this provider cannot edit, only generate.".into());
            fields = fields
                .child(labelled(
                    "Base URL",
                    text(self, Field::BaseUrl),
                    String::new(),
                    cx,
                ))
                .child(labelled(
                    key_label,
                    ui::password(self.input(Field::Key))
                        .revealable()
                        .width(width),
                    String::new(),
                    cx,
                ))
                .child(labelled(
                    "API format",
                    format_picker.disabled(self.look_only),
                    "What the requests look like on the wire.".into(),
                    cx,
                ))
                .child(labelled(
                    "Image generation path",
                    text(self, Field::GenerationPath),
                    row.generation_url(),
                    cx,
                ))
                .child(labelled(
                    "Edit path",
                    text(self, Field::EditPath),
                    edit_hint,
                    cx,
                ))
                .child(labelled(
                    "Image format",
                    shape.disabled(self.look_only),
                    "Leave as it is unless the provider's two endpoints disagree.".into(),
                    cx,
                ));
        } else if format == "openai-api" {
            let defaults = row.picture_defaults.clone().unwrap_or_default();
            let value = |key: &str| defaults[key].as_str().unwrap_or_default().to_string();
            let (background, file) = (value("background"), value("outputFormat"));
            let quality = picker(
                &mut self.quality,
                choices(&[("low", "Low"), ("medium", "Medium"), ("high", "High")]),
                Some(value("quality"))
                    .filter(|q| !q.is_empty())
                    .unwrap_or_else(|| "medium".into()),
                |page: &mut Self, value, _, cx| page.set_picture_default("quality", value, cx),
                window,
                cx,
            );
            // JPEG has no transparency, so the two are never both offered.
            let mut backgrounds = vec![("", "Automatic"), ("opaque", "Solid")];
            if file != "jpeg" {
                backgrounds.push(("transparent", "Transparent"));
            }
            let mut files = vec![("", "PNG"), ("webp", "WebP")];
            if background != "transparent" {
                files.push(("jpeg", "JPEG"));
            }
            let background = picker(
                &mut self.background,
                choices(&backgrounds),
                background,
                |page: &mut Self, value, _, cx| page.set_picture_default("background", value, cx),
                window,
                cx,
            );
            let file = picker(
                &mut self.file_type,
                choices(&files),
                file,
                |page: &mut Self, value, _, cx| page.set_picture_default("outputFormat", value, cx),
                window,
                cx,
            );
            fields = fields
                .child(parts::muted(
                    "Uses your OpenAI key. You pay for each picture.",
                    cx,
                ))
                .child(labelled("Quality", quality.disabled(self.look_only), "High costs about five times Low for the same picture.".into(), cx))
                .child(labelled("Background", background.disabled(self.look_only), "Transparent needs PNG or WebP.".into(), cx))
                .child(labelled("File type", file.disabled(self.look_only), "WebP and JPEG are smaller files than PNG.".into(), cx));
        } else {
            fields = fields
                .child(parts::muted(
                    "Uses your ChatGPT plan and its limits. Sign in under Codex.",
                    cx,
                ))
                .child(labelled(
                    "Drawing model",
                    text(self, Field::DrawingModel),
                    format!(
                        "The chat model that asks for the picture. Empty uses {}.",
                        images::CODEX_DEFAULT_CARRIER_MODEL
                    ),
                    cx,
                ));
        }

        let count = row.models.len();
        let mut line = images::format_label(&format).to_string();
        if count > 0 {
            line = format!(
                "{line} · {count} image model{}",
                if count == 1 { "" } else { "s" }
            );
        }
        let missing = if row.is_ready() {
            None
        } else if !row.enabled {
            Some("Off")
        } else if row.base_url.trim().is_empty() {
            Some("No address")
        } else {
            Some("No key")
        };
        let badges: Vec<AnyElement> = missing
            .map(|words| ui::badge(words, ui::Tone::Warning, cx).into_any_element())
            .into_iter()
            .collect();
        let this = cx.entity().downgrade();
        let enable = ui::switch("image-enable", row.enabled, format!("Enable {}", row.name))
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |page, cx| page.edit(move |p| p.enabled = on, cx));
            })
            .into_any_element();
        let actions = if self.look_only {
            Vec::new()
        } else {
            vec![enable]
        };
        let head = parts::card_head(&row.id, &row.name, line, badges, actions, cx);
        let mut body = div().flex().flex_col().gap(space.s4).p(space.s4);
        if let Some(error) = self.error.clone() {
            body = body.child(ui::inline_error(error, cx));
        }
        body = body
            .child(fields)
            .children((!self.look_only).then(|| self.probe_part(&row, cx)))
            .child(self.model_list(&row, cx))
            .children(self.video_list(&format, cx));
        body = body.children((!self.look_only).then(|| if row.built_in {
            parts::muted(
                "Comes with Aurora, so it can't be removed.",
                cx,
            )
            .into_any_element()
        } else {
            let name = row.name.clone();
            div()
                .flex()
                .child(
                    ui::button("image-delete", "Delete provider", ui::ButtonKind::Ghost, cx)
                        .on_click(cx.listener(move |page, _, window, cx| {
                            page.ask_delete(name.clone(), window, cx)
                        })),
                )
                .into_any_element()
        }));
        div().child(ui::card(cx).child(head).child(body))
    }
}

#[cfg(test)]
mod tests;
