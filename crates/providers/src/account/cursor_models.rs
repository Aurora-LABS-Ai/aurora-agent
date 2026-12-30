//! The models of the signed-in Cursor account: which of them the picker offers
//! (`CursorProviderCard`, its models section).

use aurora_theme::{Role, TextRole};
use std::sync::Arc;

use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::parts as page_parts;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub older: bool,
    pub thinking: bool,
    /// How many reasoning levels it can be asked for.
    pub levels: usize,
    /// The model row it is saved under (`cursor::<stem>`).
    pub stem: String,
}

pub fn rows(catalogue: &Value) -> Vec<Row> {
    catalogue["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|view| {
            let model = &view["model"];
            let id = model["modelId"].as_str()?.to_string();
            Some(Row {
                name: model["displayName"].as_str().unwrap_or(&id).to_string(),
                enabled: model["enabled"] == true,
                older: view["isLegacy"] == true,
                thinking: model["supportsThinking"] == true,
                levels: model["efforts"].as_array().map_or(0, Vec::len),
                stem: view["baseModelId"].as_str().unwrap_or(&id).to_string(),
                id,
            })
        })
        .collect()
}

/// What the list shows: the search, and older models only when asked for.
pub fn shown<'a>(rows: &'a [Row], query: &str, older: bool) -> Vec<&'a Row> {
    let query = query.trim().to_lowercase();
    rows.iter()
        .filter(|r| older || !r.older || r.enabled || !query.is_empty())
        .filter(|r| {
            query.is_empty()
                || r.name.to_lowercase().contains(&query)
                || r.id.to_lowercase().contains(&query)
        })
        .collect()
}

pub struct CursorModels {
    models: Arc<Models>,
    /// A window that may not change anything: the saved list, to read.
    look_only: bool,
    /// The row whose context window is being typed.
    editing: Option<(String, Entity<ui::InputState>, Subscription)>,
    rows: Vec<Row>,
    loaded: bool,
    error: Option<String>,
    query: Entity<ui::InputState>,
    older: bool,
    loading: bool,
    _typed: Subscription,
}

impl CursorModels {
    pub fn new(models: Arc<Models>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search models"));
        let typed = cx.subscribe(&query, |_, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                cx.notify();
            }
        });
        let mut list = Self {
            models,
            editing: None,
            rows: Vec::new(),
            loaded: false,
            error: None,
            query,
            older: false,
            loading: false,
            look_only: false,
            _typed: typed,
        };
        list.read("cursor_models_list", cx);
        list
    }

    /// The list as saved: nothing to tick, edit or ask Cursor for.
    pub fn saved(models: Arc<Models>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut list = Self::new(models, window, cx);
        list.look_only = true;
        list
    }

    /// `cursor_models_list` for what is saved, `cursor_models_refresh` to ask
    /// Cursor again.
    fn read(&mut self, command: &'static str, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = host.call(command, json!({})).await;
            let _ = this.update(cx, |list, cx| {
                list.loading = false;
                list.loaded = true;
                match result {
                    Ok(catalogue) => {
                        list.rows = rows(&catalogue);
                        list.error = None;
                    }
                    Err(e) => list.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Shown at once; put back if the engine refuses.
    fn set(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else {
            return;
        };
        row.enabled = enabled;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let result = host
                .call(
                    "cursor_model_set_enabled",
                    json!({ "modelId": id, "enabled": enabled }),
                )
                .await;
            let _ = this.update(cx, |list, cx| {
                if let Err(e) = result {
                    if let Some(row) = list.rows.iter_mut().find(|r| r.id == id) {
                        row.enabled = !enabled;
                    }
                    list.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl CursorModels {
    /// A number to read, until a click asks to change it. Cursor sends none,
    /// so what is saved here is the person's to correct.
    fn context_window(&self, stem: &str, saved: Option<i64>, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let size = t.control.sm;
        let row = div().flex().flex_none().items_center().gap(space.s1h);
        if let Some((editing, input, _)) = &self.editing {
            if editing == stem {
                return row
                    .child(ui::number(input).width(theme::MENU_WIDTH * 0.6))
                    .child(
                        ui::button("window-save", "Save", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(|list, _, _, cx| list.save_window(cx))),
                    );
            }
        }
        let words = saved.map_or_else(
            || "context unset".to_string(),
            |w| format!("{}K context", w / 1000),
        );
        let stem = stem.to_string();
        if self.look_only {
            return row.child(page_parts::muted(words, cx));
        }
        row.child(page_parts::muted(words, cx)).child(
            ui::icon_button(
                SharedString::from(format!("window-{stem}")),
                ui::Name::Sliders,
                "Edit context window",
                size,
                cx,
            )
            .on_click(cx.listener(move |list, _, window, cx| {
                let value = saved.map(|w| w.to_string()).unwrap_or_default();
                let input = cx.new(|cx| {
                    ui::InputState::new(window, cx)
                        .placeholder("Tokens")
                        .default_value(value)
                });
                let entered = cx.subscribe(&input, |list, _, event: &ui::InputEvent, cx| {
                    if matches!(event, ui::InputEvent::PressEnter { .. }) {
                        list.save_window(cx);
                    }
                });
                list.editing = Some((stem.clone(), input, entered));
                cx.notify();
            })),
        )
    }

    fn save_window(&mut self, cx: &mut Context<Self>) {
        let Some((stem, input, _)) = self.editing.take() else {
            return;
        };
        let value = crate::fields::whole(&input.read(cx).value());
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let result = models
                .edit_model(&format!("cursor::{stem}"), move |m| {
                    m.context_window = value
                })
                .await;
            let _ = this.update(cx, |list, cx| {
                list.error = result.err();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for CursorModels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let windows: std::collections::HashMap<String, Option<i64>> = self.models.read(|s| {
            s.models_of("cursor")
                .into_iter()
                .map(|m| (m.model_key.clone(), m.context_window))
                .collect()
        });
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let t_icon = theme::icon::MD;
        let query = self.query.read(cx).value().to_string();
        let picked = self.rows.iter().filter(|r| r.enabled).count();
        let older = self.rows.iter().filter(|r| r.older && !r.enabled).count();
        let mut out = div().flex().flex_col().gap(space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(
                    page_parts::hint(
                        format!("{picked} of {} in your picker", self.rows.len()),
                        color.text_muted,
                        cx,
                    )
                    .flex_1(),
                )
                .child(ui::search(&self.query).width(theme::MENU_WIDTH))
                .children((!self.look_only).then(|| {
                    ui::button(
                        "cursor-reload",
                        if self.loading { "Loading…" } else { "Reload" },
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .disabled(self.loading)
                    .on_click(cx.listener(|list, _, _, cx| list.read("cursor_models_refresh", cx)))
                })),
        );
        if let Some(error) = self.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        if !self.loaded {
            return out.child(page_parts::muted("Reading your models…", cx));
        }
        let shown: Vec<Row> = shown(&self.rows, &query, self.older)
            .into_iter()
            .cloned()
            .collect();
        if shown.is_empty() {
            out = out.child(page_parts::muted(
                if self.rows.is_empty() && self.look_only {
                    "No models saved.".to_string()
                } else if self.rows.is_empty() {
                    "No models yet. Press Reload to ask Cursor for them.".to_string()
                } else {
                    format!("No model matches “{}”.", query.trim())
                },
                cx,
            ));
        }
        for row in shown {
            let this = cx.entity().downgrade();
            let id = row.id.clone();
            let mut detail = row.id.clone();
            if row.thinking {
                detail.push_str(" · Thinking");
            }
            if row.levels > 1 {
                detail.push_str(&format!(" · {} levels", row.levels));
            }
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .py(space.s1)
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .map(|line| {
                        if self.look_only {
                            // A mark, not a control: nothing here can be changed.
                            return line.child(
                                div()
                                    .w(t_icon)
                                    .flex_none()
                                    .children(row.enabled.then(|| ui::icon(ui::Name::Check))),
                            );
                        }
                        line.child(
                            ui::tick_box(SharedString::from(format!("cursor-{id}")), row.enabled, "")
                                .on_change(move |on, _, cx| {
                                    let id = id.clone();
                                    let _ = this.update(cx, |list, cx| list.set(id, on, cx));
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_role(Role::Name, cx)
                            .child(row.name),
                    )
                    .child(page_parts::muted(detail, cx))
                    .children(
                        windows
                            .get(&row.stem)
                            .map(|w| self.context_window(&row.stem, *w, cx)),
                    ),
            );
        }
        if older > 0 && query.trim().is_empty() {
            let label = if self.older {
                format!("Hide {older} older")
            } else {
                format!("Show {older} older")
            };
            out = out.child(div().flex().child(
                ui::button("cursor-older", label, ui::ButtonKind::Ghost, cx).on_click(cx.listener(
                    |list, _, _, cx| {
                        list.older = !list.older;
                        cx.notify();
                    },
                )),
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{rows, shown};
    use serde_json::json;

    #[test]
    fn older_models_wait_to_be_asked_for_unless_searched_or_picked() {
        let catalogue = json!({"models": [
            {"model": {"modelId": "new", "displayName": "New", "enabled": true}, "isLegacy": false},
            {"model": {"modelId": "old-a", "displayName": "Old A", "enabled": false}, "isLegacy": true},
            {"model": {"modelId": "old-b", "displayName": "Old B", "enabled": true}, "isLegacy": true}
        ]});
        let rows = rows(&catalogue);
        let ids = |q: &str, older| -> Vec<&str> {
            shown(&rows, q, older)
                .iter()
                .map(|r| r.id.as_str())
                .collect()
        };
        assert_eq!(ids("", false), ["new", "old-b"]);
        assert_eq!(ids("", true), ["new", "old-a", "old-b"]);
        assert_eq!(ids("old a", false), ["old-a"]);
    }
}
