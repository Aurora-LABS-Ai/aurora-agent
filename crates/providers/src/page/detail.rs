//! One provider's own page: its state and its tabs. The way back and the name
//! are in the page's header band.

use aurora_models::Provider;
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::brand::{self, AvatarSize};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{dot_of, who, ProvidersPage, VERDA};
use crate::models_tab::ModelTest;
use crate::parts;

impl ProvidersPage {
    pub(super) fn image_page(&self) -> Div {
        div().flex().flex_col().children(self.image.clone())
    }

    /// The model the header's test button asks: the one in use if it is this
    /// provider's, else its first.
    fn default_test(&mut self, provider: &Provider, cx: &mut Context<Self>) -> Option<Entity<ModelTest>> {
        if !provider.is_ready() || self.look_only.is_some() {
            return None;
        }
        let row = self.models.read(|s| {
            let rows = s.models_of(&provider.id);
            rows.iter()
                .find(|m| m.selection() == s.selected_model)
                .or_else(|| rows.first())
                .map(|m| m.id.clone())
        })?;
        if self.header_test.as_ref().is_none_or(|(made, _)| *made != row) {
            let models = self.models.clone();
            let id = row.clone();
            self.header_test = Some((row, cx.new(|cx| ModelTest::new(models, id, cx))));
        }
        self.header_test.as_ref().map(|(_, test)| test.clone())
    }

    pub(super) fn provider_page(
        &mut self,
        provider: Provider,
        models: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = if !provider.enabled {
            "Disabled"
        } else if provider.is_ready() {
            "Ready"
        } else {
            "No key"
        };
        let noun = if models == 1 { "model" } else { "models" };
        let kind = provider
            .provider_type
            .clone()
            .unwrap_or_else(|| "custom".into());
        let status = format!("{state} · {models} {noun} · {kind}");
        let has_card = provider.id == VERDA
            || self.account.is_some()
            || self.anthropic.is_some()
            || self.signin.is_some()
            || self.modal.is_some()
            || self.plan.is_some()
            || self.ark.is_some();
        let test = self.default_test(&provider, cx);
        let id = provider.id.clone();
        let t = theme::get(cx);
        let space = t.space;
        let band = div()
            .flex()
            .items_center()
            .gap(space.s3)
            .child(brand::avatar(who(&provider), AvatarSize::Regular, cx))
            // The name is in the page's header band above.
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(space.s1h)
                    .child(parts::dot(dot_of(&provider), cx))
                    .child(parts::muted(status, cx)),
            )
            .children(test)
            // A card that reads nothing has no switch of its own.
            .when((!has_card || self.accounts_look_only(&provider.id)) && self.look_only.is_none(), |d| {
                let this = cx.entity().downgrade();
                d.child(
                    ui::switch(
                        "enable",
                        provider.enabled,
                        format!("Enable {}", provider.name),
                    )
                    .on_change(move |on, _, cx| {
                        let _ = this.update(cx, |this, cx| this.set_enabled(id.clone(), on, cx));
                    }),
                )
            });
        let count = if provider.id == "cursor" {
            "Models".to_string()
        } else {
            format!("Models {models}")
        };
        let mut entries = vec![("models", count)];
        // The sign-ins have no tab until their cards are built.
        if has_card || self.connection.is_some() {
            entries.push(("connection", "Connection".to_string()));
        }
        entries.push(("advanced", "Advanced".to_string()));
        let chosen: SharedString = if entries.iter().any(|(id, _)| *id == self.tab.as_ref()) {
            self.tab.clone()
        } else {
            "models".into()
        };
        let this = cx.entity().downgrade();
        let strip =
            ui::tabs("provider-tabs", entries, chosen.clone()).on_change(move |next, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.tab = next;
                    cx.notify();
                });
            });
        let body = match chosen.as_ref() {
            // The account card, where there is one, sits above the fields.
            "connection" => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.s4)
                    .children(self.verda.clone())
                    .children((provider.id == VERDA && self.accounts_look_only(VERDA)).then(|| {
                        crate::account::not_read_card(VERDA, "Verda", cx)
                    }))
                    .children(self.account.clone())
                    .children(self.anthropic.clone())
                    .children(self.signin.clone())
                    .children(self.modal.clone())
                    .children(self.plan.clone())
                    .children(self.ark.clone())
                    .children(self.connection.clone())
                    .into_any_element(),
            ),
            "advanced" => self.advanced.clone().map(IntoElement::into_any_element),
            _ => match &self.cursor_saved {
                Some(saved) => Some(saved.clone().into_any_element()),
                None => self.models_tab.clone().map(IntoElement::into_any_element),
            },
        };
        div()
            .flex()
            .flex_col()
            .gap(space.s4)
            .child(band)
            .child(strip)
            .children(body)
    }
}
