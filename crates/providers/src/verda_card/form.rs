//! Adding an account or changing its login (`VerdaAccountForm.tsx`).

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use super::VerdaCard;
use crate::parts;
use crate::verda::data::{Account, AccountInput};

pub(super) struct Form {
    /// The account being edited; `None` adds one.
    pub(super) editing: Option<Account>,
    name: Entity<ui::InputState>,
    client_id: Entity<ui::InputState>,
    secret: Entity<ui::InputState>,
    key: Entity<ui::InputState>,
    pub(super) error: Option<String>,
    _submit: Vec<Subscription>,
}

impl Form {
    pub(super) fn new(
        account: Option<Account>,
        window: &mut Window,
        cx: &mut Context<VerdaCard>,
    ) -> Self {
        let stored = account.as_ref();
        let client_hint = stored.and_then(|a| a.client_id_hint.as_ref()).map_or_else(
            || "From Verda's console".to_string(),
            |h| format!("Stored: {h}"),
        );
        let secret_hint = if stored.is_some_and(|a| a.has_cloud) {
            "Stored"
        } else {
            "From Verda's console"
        };
        let key_hint = stored
            .and_then(|a| a.key_hint.as_ref())
            .map_or_else(|| "dc_…".to_string(), |h| format!("Stored: {h}"));
        let name_value = stored.map(|a| a.name.clone()).unwrap_or_default();
        let name = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("For example: main, spare, aurora-build")
                .default_value(name_value)
        });
        let client_id = cx.new(|cx| ui::InputState::new(window, cx).placeholder(client_hint));
        let secret = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder(secret_hint)
                .masked(true)
        });
        let key = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder(key_hint)
                .masked(true)
        });
        let _submit = [&name, &client_id, &secret, &key]
            .into_iter()
            .map(|state| {
                cx.subscribe(state, |card, _, event: &ui::InputEvent, cx| {
                    if matches!(event, ui::InputEvent::PressEnter { .. }) {
                        card.save_form(cx);
                    }
                })
            })
            .collect();
        name.focus_handle(cx).focus(window, cx);
        Self {
            editing: account,
            name,
            client_id,
            secret,
            key,
            error: None,
            _submit,
        }
    }

    pub(super) fn edits(&self, id: &str) -> bool {
        self.editing.as_ref().is_some_and(|a| a.id == id)
    }

    /// Only what was typed, when editing: an empty field keeps what is stored.
    pub(super) fn input(&self, cx: &App) -> AccountInput {
        let read = |state: &Entity<ui::InputState>| state.read(cx).value().to_string();
        let typed =
            |value: String| (self.editing.is_none() || !value.trim().is_empty()).then_some(value);
        let name = read(&self.name);
        AccountInput {
            name: (self.editing.as_ref().is_none_or(|a| a.name != name)).then_some(name),
            inference_key: typed(read(&self.key)),
            client_id: typed(read(&self.client_id)),
            client_secret: typed(read(&self.secret)),
        }
    }
}

fn labelled(label: &'static str, state: &Entity<ui::InputState>, disabled: bool, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .child(parts::hint(label, t.color.text_muted, cx))
        .child(
            ui::field(state)
                .width(theme::MENU_WIDTH * 1.4)
                .disabled(disabled),
        )
}

impl VerdaCard {
    pub(super) fn form_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(form) = &self.form else { return div() };
        let t = theme::get(cx);
        let space = t.space;
        let editing = form.editing.is_some();
        let busy = self.busy;
        let help = if editing {
            "Leave a field empty to keep what is stored."
        } else {
            "Without a chat key, Aurora makes one."
        };
        let save = ui::button(
            "form-save",
            if editing {
                "Save changes"
            } else {
                "Add account"
            },
            ui::ButtonKind::Primary,
            cx,
        )
        .disabled(busy)
        .on_click(cx.listener(|this, _, _, cx| this.save_form(cx)));
        let cancel = ui::button("form-cancel", "Cancel", ui::ButtonKind::Secondary, cx)
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.form = None;
                cx.notify();
            }));
        let mut out = div()
            .flex()
            .flex_col()
            .gap(space.s3)
            .child(labelled("Name", &form.name, busy, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space.s3)
                    .child(labelled("Client ID", &form.client_id, busy, cx))
                    .child(labelled("Client Secret", &form.secret, busy, cx)),
            )
            .child(labelled("Chat key (optional)", &form.key, busy, cx))
            .child(parts::muted(
                format!("Find them in Verda under Credentials → Cloud API credentials. {help}"),
                cx,
            ));
        if let Some(error) = form.error.clone() {
            out = out.child(ui::inline_error(error, cx));
        }
        out.child(div().flex().gap(space.s2).child(save).child(cancel))
    }
}
