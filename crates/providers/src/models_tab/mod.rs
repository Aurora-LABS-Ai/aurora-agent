//! A provider's Models tab: its rows, asking the provider for its list, adding
//! by id, and one model's own page.

mod add;
mod editor;
mod row;
mod test;
pub(crate) use test::ModelTest;
#[cfg(test)]
pub(crate) use test::lines as test_lines;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use crate::models_dev::Catalog;
use crate::parts;
use add::Fetch;
use editor::Editor;

type Job = Box<dyn FnOnce(Arc<Models>) -> Pin<Box<dyn Future<Output = Result<(), String>>>>>;

pub struct ModelsTab {
    models: Arc<Models>,
    catalog: Arc<Catalog>,
    provider_id: String,
    /// Writes go one at a time, in the order they were made.
    writes: async_channel::Sender<Job>,
    error: Option<String>,
    add_input: Entity<ui::InputState>,
    adding: bool,
    add_note: Option<String>,
    fetch: Fetch,
    editing: Option<Editor>,
    /// False when this engine cannot give the public model list.
    catalog_offered: bool,
    /// Model tests, by row id.
    tests: std::collections::HashMap<String, Entity<ModelTest>>,
    /// The window refuses changes: nothing that would make one is drawn.
    pub(crate) look_only: bool,
    _subscriptions: Vec<Subscription>,
}

impl ModelsTab {
    pub fn new(
        models: Arc<Models>,
        catalog: Arc<Catalog>,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (writes, jobs) = async_channel::unbounded::<Job>();
        let writer = models.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(job) = jobs.recv().await {
                if let Err(error) = job(writer.clone()).await {
                    let shown = this.update(cx, |this, cx| {
                        this.error = Some(error);
                        cx.notify();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            }
        })
        .detach();
        let add_input = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("Model ID — e.g. gpt-5, claude-sonnet-4-5, deepseek-chat")
        });
        let entered = cx.subscribe_in(
            &add_input,
            window,
            |this, _, event: &ui::InputEvent, window, cx| match event {
                ui::InputEvent::PressEnter { .. } => this.add_typed(window, cx),
                ui::InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut tab = Self {
            models,
            catalog,
            provider_id,
            writes,
            error: None,
            add_input,
            adding: false,
            add_note: None,
            fetch: Fetch::default(),
            editing: None,
            catalog_offered: true,
            tests: Default::default(),
            look_only: false,
            _subscriptions: vec![entered],
        };
        tab.check_catalog(cx);
        tab
    }

    fn queue(&mut self, job: Job, cx: &mut Context<Self>) {
        self.error = None;
        // The writer lives as long as the tab; a failure here means it is closing.
        if self.writes.try_send(job).is_err() {
            self.error = Some("The change could not be saved.".into());
        }
        cx.notify();
    }

    /// Price and limit buttons are offered only when the engine has the list.
    fn check_catalog(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        let catalog = self.catalog.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = catalog.entries(&*host, false).await {
                let _ = this.update(cx, |this, cx| {
                    this.catalog_offered = !error.starts_with("unknown command");
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for ModelsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (gap, md) = (t.space.s3, t.space.s4);
        let mut out = div().flex().flex_col().gap(gap);
        if let Some(error) = self.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        if self.editing.is_some() {
            return out.child(self.editor_page(window, cx));
        }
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
            return out.child(parts::muted("This provider was removed.", cx));
        };
        if provider.id == "cursor" {
            return out.child(parts::muted(
                "Switch Cursor's models on under Connection.",
                cx,
            ));
        }
        let look_only = self.look_only;
        if !look_only && crate::wires::is_opencode(&provider) {
            out = out.child(parts::muted(
                "Change a model's Format only when it starts failing.",
                cx,
            ));
        }
        if !look_only && provider.id == "modal" {
            out = out.child(parts::muted(
                "These are the workspace's running endpoints.",
                cx,
            ));
        }
        let list = if rows.is_empty() {
            ui::card(cx)
                .p(md)
                .child(parts::muted("No models yet — add one below.", cx))
        } else {
            let mut card = ui::card(cx);
            for (index, model) in rows.iter().enumerate() {
                card = card.child(self.row(&provider, model, index, cx));
            }
            card
        };
        out = out.child(list);
        // Only once the row can actually ask, and never for Antigravity, whose
        // list comes from its account.
        if !look_only
            && provider.id != "antigravity"
            && (provider.has_any_key() || !provider.requires_api_key)
        {
            out = out.child(self.fetch_view(&provider, &rows, cx));
        }
        if look_only {
            return out;
        }
        out.child(self.add_view(cx))
    }
}
