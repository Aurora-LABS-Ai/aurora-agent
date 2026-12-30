//! Asking the provider for its models, and adding one by id
//! (`FetchModelsRow`, `AddModelRow`).

use aurora_theme::{Role, TextRole};
use std::collections::HashSet;

use aurora_models::{Model, Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;

use super::ModelsTab;
use crate::models_dev::{self, Entry};
use crate::parts;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Found {
    pub id: String,
    pub display_name: Option<String>,
}

#[derive(Default)]
pub(super) struct Fetch {
    busy: bool,
    error: Option<String>,
    found: Option<Vec<Found>>,
    picked: HashSet<String>,
    adding: bool,
    scroll: ScrollHandle,
}

/// A row for `key`, with what the public list says about it. The id stays as
/// typed: it is the exact string sent to the provider.
pub fn new_row(provider_id: &str, key: &str, entry: Option<Entry>) -> Model {
    let mut model = Model::new(provider_id, key);
    model.supports_tool_stream = true;
    if let Some(e) = entry {
        model.label = Some(e.name);
        model.context_window = e.context_window;
        model.max_output_tokens = e.max_output_tokens;
        model.supports_vision = e.vision;
        model.supports_thinking = e.thinking;
        model.supports_tool_stream = e.tools;
        model.price_cache_hit_per_mtok = e.price_cache_read;
        model.price_cache_miss_per_mtok = e.price_in;
        model.price_output_per_mtok = e.price_out;
        model.price_cache_write_per_mtok = e.price_cache_write;
        model.reasoning = e.reasoning;
    }
    model
}

async fn add_one(
    models: &Models,
    catalog: &models_dev::Catalog,
    provider: &Provider,
    key: &str,
) -> Result<bool, String> {
    let host = models.host();
    // Without the list the model is still added, with defaults.
    let entry = catalog
        .entries(&*host, false)
        .await
        .ok()
        .and_then(|list| models_dev::lookup(&list, key, provider.provider_type.as_deref()));
    let known = entry.is_some();
    models.add_model(new_row(&provider.id, key, entry)).await?;
    Ok(known)
}

impl ModelsTab {
    pub(super) fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.add_input.read(cx).value().trim().to_string();
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return;
        };
        if key.is_empty() || self.adding {
            return;
        }
        self.adding = true;
        self.add_note = None;
        self.error = None;
        let models = self.models.clone();
        let catalog = self.catalog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = add_one(&models, &catalog, &provider, &key).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match result {
                    Ok(known) => {
                        this.add_input.update(cx, |input, cx| input.set_value("", window, cx));
                        if !known {
                            this.add_note = Some("Not on models.dev. Added with default values.".into());
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn get_models(&mut self, provider: &Provider, cx: &mut Context<Self>) {
        if self.fetch.busy {
            return;
        }
        self.fetch.busy = true;
        self.fetch.error = None;
        let host = self.models.host();
        let args = json!({
            "baseUrl": provider.base_url,
            "apiKey": provider.api_key,
            "providerType": provider.provider_type,
        });
        cx.spawn(async move |this, cx| {
            let answer = host
                .call("provider_list_models", args)
                .await
                .and_then(|value| {
                    serde_json::from_value::<Vec<Found>>(value)
                        .map_err(|e| format!("The list could not be read: {e}"))
                });
            let _ = this.update(cx, |this, cx| {
                this.fetch.busy = false;
                match answer {
                    Ok(found) => {
                        this.fetch.found = Some(found);
                        this.fetch.picked.clear();
                    }
                    // Shown as the engine worded it: it says which failure it was.
                    Err(error) => {
                        this.fetch.error = Some(error);
                        this.fetch.found = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn add_picked(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.fetch.adding || self.fetch.picked.is_empty() {
            return;
        }
        self.fetch.adding = true;
        let keys: Vec<String> = self
            .fetch
            .found
            .iter()
            .flatten()
            .filter(|f| self.fetch.picked.contains(&f.id))
            .map(|f| f.id.clone())
            .collect();
        let models = self.models.clone();
        let catalog = self.catalog.clone();
        cx.spawn(async move |this, cx| {
            // One after another: they all write the same list.
            let mut result = Ok(());
            for key in keys {
                if let Err(error) = add_one(&models, &catalog, &provider, &key).await {
                    result = Err(error);
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.fetch.adding = false;
                match result {
                    Ok(()) => {
                        this.fetch.found = None;
                        this.fetch.picked.clear();
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn fetch_view(
        &mut self,
        provider: &Provider,
        rows: &[Model],
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let space = t.space;
                let note = match (&self.fetch.error, &self.fetch.found) {
            (Some(error), _) => error.clone(),
            (None, Some(found)) => {
                let s = if found.len() == 1 { "" } else { "s" };
                format!(
                    "{} model{s} from this provider. Pick the ones you want.",
                    found.len()
                )
            }
            (None, None) => {
                "Reads this provider's own list.".into()
            }
        };
        let ask = ui::button(
            "get-models",
            if self.fetch.busy {
                "Asking…"
            } else {
                "Get models"
            },
            ui::ButtonKind::Secondary,
            cx,
        )
        .disabled(self.fetch.busy)
        .on_click(cx.listener({
            let provider = provider.clone();
            move |this, _, _, cx| this.get_models(&provider, cx)
        }));
        let mut out = div().flex().flex_col().gap(space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(space.s3)
                .child(ask)
                .child(parts::muted(note, cx).flex_1().min_w_0()),
        );
        let Some(found) = self.fetch.found.clone().filter(|f| !f.is_empty()) else {
            return out;
        };
        let existing: HashSet<&str> = rows.iter().map(|m| m.model_key.as_str()).collect();
        let selectable: Vec<String> = found
            .iter()
            .filter(|f| !existing.contains(f.id.as_str()))
            .map(|f| f.id.clone())
            .collect();
        let all =
            !selectable.is_empty() && selectable.iter().all(|id| self.fetch.picked.contains(id));
        let all_label = if all {
            "Clear selection".to_string()
        } else {
            format!("Select all {}", selectable.len())
        };
        let actions = div()
            .flex()
            .gap(space.s2)
            .child(
                ui::button("fetch-all", all_label, ui::ButtonKind::Ghost, cx)
                    .disabled(selectable.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.fetch.picked = if all {
                            HashSet::new()
                        } else {
                            selectable.iter().cloned().collect()
                        };
                        cx.notify();
                    })),
            )
            .child(
                ui::button("fetch-close", "Close", ui::ButtonKind::Ghost, cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.fetch.found = None;
                        this.fetch.picked.clear();
                        cx.notify();
                    }),
                ),
            );
        let mut list = div()
            .id("fetched")
            .flex()
            .flex_col()
            .gap(space.s1h)
            .max_h(theme::BLOCK_MAX_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&self.fetch.scroll);
        for f in &found {
            let already = existing.contains(f.id.as_str());
            let id = f.id.clone();
            let this = cx.entity().downgrade();
            let tick = ui::tick_box(
                SharedString::from(format!("pick-{id}")),
                already || self.fetch.picked.contains(&id),
                f.id.clone(),
            )
            .disabled(already)
            .on_change(move |on, _, cx| {
                let id = id.clone();
                let _ = this.update(cx, |this, cx| {
                    if on {
                        this.fetch.picked.insert(id);
                    } else {
                        this.fetch.picked.remove(&id);
                    }
                    cx.notify();
                });
            });
            let mut line = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(space.s2)
                .child(tick);
            if let Some(name) = &f.display_name {
                line = line.child(parts::muted(name.clone(), cx));
            }
            if already {
                line = line.child(parts::hint("added", theme::get(cx).color.text_subtle, cx).text_role(Role::Quiet, cx));
            }
            list = list.child(line.text_role(Role::Name, cx));
        }
        let count = self.fetch.picked.len();
        let label = if self.fetch.adding {
            "Adding…".to_string()
        } else if count == 0 {
            "Select models to add".to_string()
        } else {
            format!("Add {count} model{}", if count == 1 { "" } else { "s" })
        };
        let add = ui::button("fetch-add", label, ui::ButtonKind::Primary, cx)
            .disabled(self.fetch.adding || count == 0)
            .on_click(cx.listener({
                let provider = provider.clone();
                move |this, _, _, cx| this.add_picked(provider.clone(), cx)
            }));
        out = out.child(
            ui::card(cx)
                .p(space.s3)
                .gap(space.s2)
                .child(actions)
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(list)
                        .child(ui::scroll_bars("fetched-bar", &self.fetch.scroll)),
                )
                .child(div().flex().child(add)),
        );
        out
    }

    pub(super) fn add_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let empty = self.add_input.read(cx).value().trim().is_empty();
        let add = ui::button(
            "add-model",
            if self.adding { "Adding…" } else { "Add" },
            ui::ButtonKind::Primary,
            cx,
        )
        .disabled(self.adding || empty)
        .on_click(cx.listener(|this, _, window, cx| this.add_typed(window, cx)));
        let mut out = div().flex().flex_col().gap(space.s1h).child(
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(
                    div().flex_1().min_w_0().child(
                        ui::field(&self.add_input)
                            .width(theme::COLUMN_WIDTH + theme::RAIL_MAX_WIDTH)
                            .disabled(self.adding),
                    ),
                )
                .child(add),
        );
        if let Some(note) = self.add_note.clone() {
            out = out.child(parts::muted(note, cx));
        }
        out
    }
}
