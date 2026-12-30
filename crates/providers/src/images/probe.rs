//! "Test connection" and "Discover image models" (`ImageProviderProbe.tsx`).

use aurora_models::images::{format_uses_key, ImageProvider};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::{json, Value};

use super::ImagePage;
use crate::parts;

/// What a verdict was about: a changed address, key or format makes it stale.
type About = (String, Option<String>, String);

fn about(row: &ImageProvider) -> About {
    (
        row.base_url.clone(),
        row.api_key.clone(),
        row.api_format.clone(),
    )
}

pub(super) enum Probe {
    Idle,
    Asking(&'static str),
    Tested(About, Value),
    Found(About, Vec<(String, bool)>),
    Failed(About, String),
}

impl ImagePage {
    fn ask(&mut self, command: &'static str, row: ImageProvider, cx: &mut Context<Self>) {
        let host = self.models.host();
        let asked = about(&row);
        self.probe = Probe::Asking(command);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = host.call(command, json!({ "config": row })).await;
            let _ = this.update(cx, |page, cx| {
                page.probe = match answer {
                    Err(e) => Probe::Failed(asked, e),
                    Ok(report) if command == "image_provider_test" => Probe::Tested(asked, report),
                    Ok(list) => Probe::Found(
                        asked,
                        list.as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|m| {
                                Some((m["id"].as_str()?.to_string(), m["tagged"] == true))
                            })
                            .collect(),
                    ),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn probe_part(&self, row: &ImageProvider, cx: &mut Context<Self>) -> Div {
        let space = theme::get(cx).space;
        let needs_key = format_uses_key(&row.api_format);
        let configured = if needs_key {
            !row.base_url.trim().is_empty()
                && row.api_key.as_deref().is_some_and(|k| !k.trim().is_empty())
        } else {
            row.is_ready()
        };
        let asking = match self.probe {
            Probe::Asking(command) => Some(command),
            _ => None,
        };
        let busy = asking.is_some() || !configured;
        let test_row = row.clone();
        let find_row = row.clone();
        let mut buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s2)
            .child(
                ui::button(
                    "image-test",
                    if asking == Some("image_provider_test") {
                        "Testing…"
                    } else {
                        "Test connection"
                    },
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(busy)
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.ask("image_provider_test", test_row.clone(), cx)
                })),
            )
            .child(
                ui::button(
                    "image-find",
                    if asking == Some("image_provider_discover_models") {
                        "Asking for the list…"
                    } else {
                        "Discover image models"
                    },
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(busy)
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.ask("image_provider_discover_models", find_row.clone(), cx)
                })),
            );
        if !configured {
            buttons = buttons.child(parts::muted(
                if needs_key {
                    "Needs an address and a key first."
                } else {
                    "Switch this provider on first."
                },
                cx,
            ));
        }
        let mut out = div().flex().flex_col().gap(space.s2).child(buttons);
        let now = about(row);
        match &self.probe {
            Probe::Tested(asked, report) if *asked == now => {
                let url = report["url"].as_str().unwrap_or_default().to_string();
                if report["ok"] == true {
                    let ms = report["latencyMs"].as_u64().unwrap_or(0);
                    let took = if ms < 1000 {
                        format!("{ms}ms")
                    } else {
                        format!("{:.1}s", ms as f64 / 1000.0)
                    };
                    let listed = match report["imageModels"].as_u64().unwrap_or(0) {
                        0 => "It lists no image models Aurora recognises: add yours by id below."
                            .to_string(),
                        1 => "It lists 1 image model.".into(),
                        n => format!("It lists {n} image models."),
                    };
                    out = out.child(parts::muted(
                        format!("Reached {} in {took}. {listed}", row.name),
                        cx,
                    ));
                } else {
                    let reason = report["error"]
                        .as_str()
                        .unwrap_or("The provider did not answer.");
                    out = out.child(ui::inline_error(reason.to_string(), cx));
                }
                out = out.child(parts::muted(url, cx));
            }
            Probe::Failed(asked, reason) if *asked == now => {
                out = out.child(ui::inline_error(reason.clone(), cx));
            }
            Probe::Found(asked, found) if *asked == now => {
                if found.is_empty() {
                    out = out.child(parts::muted(
                        format!("{} lists no image models. Add one by its id below.", row.name),
                        cx,
                    ));
                }
                for (index, (id, tagged)) in found.iter().enumerate() {
                    let how = if *tagged {
                        "listed as an image model"
                    } else {
                        "name suggests an image model"
                    };
                    let mut line = div()
                        .flex()
                        .items_center()
                        .gap(space.s3)
                        .child(div().child(id.clone()))
                        .child(parts::muted(how, cx));
                    if row.models.iter().any(|m| m.model_key == *id) {
                        line = line.child(parts::muted("Added", cx));
                    } else {
                        let id = id.clone();
                        line = line.child(
                            ui::button(
                                ("image-add-found", index),
                                "Add",
                                ui::ButtonKind::Ghost,
                                cx,
                            )
                            .on_click(
                                cx.listener(move |page, _, _, cx| page.add_model(id.clone(), cx)),
                            ),
                        );
                    }
                    out = out.child(line);
                }
            }
            _ => {}
        }
        out
    }
}
