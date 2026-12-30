//! A provider's Connection tab: the address and keys, and the choices that go
//! with them (`ProvidersSettings.tsx`). An account card, where a provider has
//! one, is drawn above by the page.

mod about;
mod bound;
mod keys;
pub mod kind;

use std::sync::Arc;

use aurora_models::{Models, Provider};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use self::bound::Bound;
use crate::parts;

type Change = Box<dyn Fn(&mut Provider)>;

pub struct ConnectionTab {
    models: Arc<Models>,
    provider_id: String,
    name: Bound,
    base_url: Bound,
    api_key: Bound,
    category: Entity<ui::SelectState<ui::Choices>>,
    keys: Vec<keys::Row>,
    next_key: usize,
    reveal: bool,
    pub(crate) look_only: bool,
    endpoint_open: bool,
    about: Option<Entity<ui::InputState>>,
    about_events: Option<Subscription>,
    error: Option<String>,
    /// Writes go one at a time, in the order they were made.
    writes: async_channel::Sender<Change>,
    pending: usize,
    _subscriptions: Vec<Subscription>,
}

impl ConnectionTab {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (provider, choices, category) = models.read(|s| {
            let provider = s.provider(&provider_id).cloned().unwrap_or_default();
            let choices: Vec<ui::Choice> = s
                .categories
                .categories
                .iter()
                .map(|c| ui::Choice::new(c.id.clone(), c.name.clone()))
                .collect();
            let category = s
                .categories
                .of(&provider.id, provider.is_custom)
                .to_string();
            (provider, choices, category)
        });
        let name = Bound::new(provider.name.clone(), "", false, window, cx);
        let base_url = Bound::new(
            provider.base_url.clone(),
            "https://api.example.com/v1",
            false,
            window,
            cx,
        );
        let api_key = Bound::new(provider.api_key.clone(), "sk-…", true, window, cx);
        let category = ui::select_state(choices, &category, false, window, cx);
        let subscriptions = vec![
            watch(&name, |p, v| p.name = v, window, cx),
            watch(&base_url, |p, v| p.base_url = v, window, cx),
            watch(&api_key, |p, v| p.api_key = v, window, cx),
            cx.subscribe(
                &category,
                |tab, _, event: &ui::SelectEvent<ui::Choices>, cx| {
                    if let ui::SelectEvent::Confirm(Some(chosen)) = event {
                        tab.move_to(chosen.to_string(), cx);
                    }
                },
            ),
        ];
        let (writes, jobs) = async_channel::unbounded::<Change>();
        let writer = models.clone();
        let id = provider_id.clone();
        cx.spawn(async move |this, cx| {
            // Runs on after the page is closed: what was typed is still saved.
            while let Ok(change) = jobs.recv().await {
                let result = writer.edit_provider(&id, change).await;
                let _ = this.update(cx, |tab, cx| {
                    tab.pending = tab.pending.saturating_sub(1);
                    tab.error = result.err();
                    // Refused: show what is saved, not what was typed.
                    if tab.look_only && tab.error.is_some() {
                        tab.name.forget();
                        tab.base_url.forget();
                        tab.api_key.forget();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        let mut tab = Self {
            models,
            provider_id,
            name,
            base_url,
            api_key,
            category,
            keys: Vec::new(),
            next_key: 0,
            reveal: false,
            look_only: false,
            endpoint_open: false,
            about: None,
            about_events: None,
            error: None,
            writes,
            pending: 0,
            _subscriptions: subscriptions,
        };
        for key in provider.api_keys.unwrap_or_default() {
            let row = tab.key_row(key, window, cx);
            tab.keys.push(row);
        }
        tab
    }

    fn provider(&self, _: &App) -> Option<Provider> {
        self.models.read(|s| s.provider(&self.provider_id).cloned())
    }

    fn edit(&mut self, change: impl Fn(&mut Provider) + 'static, cx: &mut Context<Self>) {
        if self.writes.try_send(Box::new(change)).is_ok() {
            self.pending += 1;
        } else {
            self.error = Some("The change could not be saved.".into());
            cx.notify();
        }
    }

    fn move_to(&mut self, category: String, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.provider_id.clone();
        cx.spawn(async move |this, cx| {
            let is_custom = models.read(|s| s.provider(&id).is_some_and(|p| p.is_custom));
            let result = models
                .edit_categories(|c| c.assign(&id, Some(&category), is_custom))
                .await;
            let _ = this.update(cx, |tab, cx| {
                tab.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn field(
        label: &'static str,
        control: impl IntoElement,
        detail: Option<String>,
        cx: &App,
    ) -> Div {
        let t = theme::get(cx);
        let mut out = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(t.space.s1h)
            .child(parts::hint(label, t.color.text_muted, cx))
            .child(control);
        if let Some(detail) = detail.filter(|d| !d.is_empty()) {
            out = out.child(parts::muted(detail, cx));
        }
        out
    }

    fn picker(
        &self,
        id: &'static str,
        name: &'static str,
        choices: &'static [kind::Choice],
        chosen: &'static str,
        set: fn(&mut Provider, &str),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity().downgrade();
        ui::segmented(id, name, choices.iter().map(|c| (c.value, c.label)), chosen).on_change(
            move |value, _, cx| {
                let _ = this.update(cx, |tab, cx| {
                    let value = value.to_string();
                    tab.edit(move |p| set(p, &value), cx);
                    cx.notify();
                });
            },
        )
    }

    /// The address: in the open where it is a choice, folded where the vendor
    /// fixes it, with the address itself readable while folded.
    fn address(&self, folded: bool, url: &str, cx: &mut Context<Self>) -> Div {
        let control = ui::field(&self.base_url.input).width(theme::COLUMN_WIDTH);
        if !folded {
            return Self::field("Base URL", control, None, cx);
        }
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let head = div()
            .id("endpoint")
            .flex()
            .items_center()
            .gap(space.s2)
            .py(space.s1)
            .rounded(t.radius.md)
            .border(theme::stroke::HAIRLINE)
            .border_color(gpui_kit::transparent_black())
            .cursor_pointer()
            .hover(move |s| s.bg(color.hover))
            .active(move |s| s.bg(color.press))
            .tab_index(0)
            .focus_visible(move |s| s.border_color(color.focus))
            .on_click(cx.listener(|tab, _, _, cx| {
                tab.endpoint_open = !tab.endpoint_open;
                cx.notify();
            }))
            .child(
                ui::chevron(
                    SharedString::from(format!("endpoint-arrow-{}", self.provider_id)),
                    self.endpoint_open,
                )
                .size(theme::icon::SM)
                    .text_color(color.text_subtle),
            )
            .child(parts::hint("Endpoint", color.text_muted, cx))
            .child(parts::muted(url.to_string(), cx).truncate());
        let mut out = div().flex().flex_col().gap(space.s1h).child(head);
        if self.endpoint_open {
            out = out.child(Self::field(
                "Base URL",
                control,
                Some("Change it only for a proxy or your own server.".into()),
                cx,
            ));
        }
        out
    }
}

/// Saves the field on every change, unless it only repeats what is stored.
fn watch(
    bound: &Bound,
    set: fn(&mut Provider, String),
    _: &mut Window,
    cx: &mut Context<ConnectionTab>,
) -> Subscription {
    cx.subscribe(
        &bound.input,
        move |tab, input, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                tab.edit(move |p| set(p, value.clone()), cx);
            }
        },
    )
}

impl Render for ConnectionTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (provider, own_format) = self.models.read(|s| {
            let provider = s.provider(&self.provider_id).cloned();
            let note = provider
                .as_ref()
                .and_then(|p| kind::own_format_note(p, &s.models_of(&p.id)));
            (provider, note)
        });
        let Some(provider) = provider else {
            return div();
        };
        self.name.follow(&provider.name, self.pending, window, cx);
        self.base_url
            .follow(&provider.base_url, self.pending, window, cx);
        self.api_key
            .follow(&provider.api_key, self.pending, window, cx);

        let t = theme::get(cx);
        let space = t.space;
        let mut card = ui::card(cx).p(space.s4).gap(space.s4).child(Self::field(
            "Category",
            ui::select(&self.category).width(theme::MENU_WIDTH),
            None,
            cx,
        ));
        if let Some((choices, chosen)) = kind::api_formats(&provider) {
            let detail = choices
                .iter()
                .find(|c| c.value == chosen)
                .map(|c| c.detail.to_string());
            let picker = self.picker(
                "api-format",
                "API format",
                choices,
                chosen,
                kind::set_api_format,
                cx,
            );
            card = card.child(Self::field("API format", picker, detail, cx));
        }
        if let Some((choices, chosen, name)) = kind::cache_lengths(&provider) {
            let detail = choices
                .iter()
                .find(|c| c.value == chosen)
                .map(|c| c.detail.to_string());
            let picker = self.picker(
                "prompt-cache",
                name,
                choices,
                chosen,
                kind::set_cache_length,
                cx,
            );
            card = card.child(Self::field("Prompt cache", picker, detail, cx));
        }
        if provider.is_custom {
            let name = ui::field(&self.name.input).width(theme::COLUMN_WIDTH);
            card = card.child(Self::field("Name", name, None, cx));
            let (choices, chosen) = kind::custom_types(&provider);
            let set: fn(&mut Provider, &str) = |p, value| p.provider_type = Some(value.to_string());
            let picker = self.picker("api-type", "Provider API type", choices, chosen, set, cx);
            card = card.child(Self::field("API type", picker, own_format, cx));
        }
        let folded = kind::endpoint_is_folded(&provider);
        if !folded {
            card = card.child(self.address(false, &provider.base_url, cx));
        }
        if provider.requires_api_key {
            let key = ui::password(&self.api_key.input)
                .revealable()
                .width(theme::COLUMN_WIDTH);
            card = card.child(Self::field("API key", key, None, cx));
            card = card.child(self.backup_view(provider.key_count(), cx));
        }
        if folded {
            card = card.child(self.address(true, &provider.base_url, cx));
        }

        let mut out = div().flex().flex_col().gap(space.s4);
        if let Some(error) = self.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        if kind::has_about(&provider) {
            if !self.look_only {
                out = out.child(self.about_view(provider.description.clone(), cx));
            } else if let Some(text) = provider.description.clone() {
                // The line to read, without the pencil that could not save.
                out = out.child(crate::parts::muted(text, cx));
            }
        }
        if self.look_only {
            out.child(crate::parts::switched_off(card))
        } else {
            out.child(card)
        }
    }
}

#[cfg(test)]
impl ConnectionTab {
    /// As typing the name does: the field changes and says so.
    pub(crate) fn type_name(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.name.input.update(cx, |input, cx| {
            input.set_value(text.clone(), window, cx);
        });
        self.edit(move |p| p.name = text.clone(), cx);
    }

    pub(crate) fn shown_name(&self, cx: &App) -> String {
        self.name.input.read(cx).value().to_string()
    }

    pub(crate) fn shown_error(&self) -> Option<String> {
        self.error.clone()
    }
}
