//! The Verda card: the accounts, the money across them, which models each one
//! has on and where chats go (`VerdaProviderCard.tsx`).

mod detail;
mod form;
mod table;

use aurora_theme::{Role, TextRole};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::parts;
use crate::verda::data::{self, Account, AccountInput, Action, CliProfile, Overview};
use crate::verda::words;
use form::Form;

/// Stays on screen across a reload, unlike other errors.
const KEY_NOT_MADE: &str = "The account is added, but Aurora could not make its chat key:";

/// A step that waits for a second press.
#[derive(Clone, Debug, PartialEq)]
enum Asking {
    Flip {
        account: String,
        code: String,
        on: bool,
    },
    DeleteKey {
        account: String,
        key: String,
    },
    Remove {
        account: String,
    },
}

pub struct VerdaCard {
    models: Arc<Models>,
    overview: Option<Overview>,
    loading: bool,
    busy: bool,
    error: Option<String>,
    note: Option<String>,
    form: Option<Form>,
    profiles: Option<Vec<CliProfile>>,
    open: HashSet<String>,
    asking: Option<Asking>,
    /// Where the keyboard goes when a question appears: its way out.
    cancel: FocusHandle,
    now_ms: i64,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl VerdaCard {
    pub fn new(models: Arc<Models>, cx: &mut Context<Self>) -> Self {
        // Keeps "Read 40 s ago" true.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(15)) // theme-exempt: how often Verda is asked again, not motion
                .await; // theme-exempt: clock refresh
            let alive = this.update(cx, |this, cx| {
                this.now_ms = now_ms();
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        let mut card = Self {
            models,
            overview: None,
            loading: false,
            busy: false,
            error: None,
            note: None,
            form: None,
            profiles: None,
            open: HashSet::new(),
            asking: None,
            cancel: cx.focus_handle(),
            now_ms: now_ms(),
        };
        card.read(false, cx);
        card
    }

    /// Reads every account; `force` asks Verda again.
    fn read(&mut self, force: bool, cx: &mut Context<Self>) {
        self.loading = true;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let answer = data::overview(&*host, force).await;
            // Ignored: the card was closed.
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.now_ms = now_ms();
                match answer {
                    Ok(overview) => {
                        this.overview = Some(overview);
                        if !this
                            .error
                            .as_deref()
                            .is_some_and(|e| e.starts_with(KEY_NOT_MADE))
                        {
                            this.error = None;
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

    /// Runs one change, says what was done, and reads again.
    fn act(&mut self, action: Action, done: impl Into<String>, cx: &mut Context<Self>) {
        self.busy = true;
        self.asking = None;
        self.error = None;
        self.note = None;
        let host = self.models.host();
        let done = done.into();
        cx.spawn(async move |this, cx| {
            let result = action.run(&*host).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.note = Some(done).filter(|d| !d.is_empty());
                        this.read(true, cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ask(&mut self, asking: Asking, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = Some(asking);
        self.cancel.focus(window, cx);
        cx.notify();
    }

    fn flip(&mut self, account: String, code: String, on: bool, cx: &mut Context<Self>) {
        let Some(overview) = &self.overview else {
            return;
        };
        let name = words::model_name(&code, &overview.catalog).to_string();
        let label = overview
            .accounts
            .iter()
            .find(|a| a.id == account)
            .map(|a| a.label.clone())
            .unwrap_or_default();
        let way = if on { "on" } else { "off" };
        let action = if on {
            Action::EnableModel { id: account, code }
        } else {
            Action::DisableModel { id: account, code }
        };
        self.act(action, format!("Turned {name} {way} for {label}."), cx);
    }

    /// A switch was pressed: ask first where today asks.
    fn pressed_switch(
        &mut self,
        account: &str,
        code: &str,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(overview) = &self.overview else {
            return;
        };
        if words::flip_question(overview, account, code, on).is_some() {
            self.ask(
                Asking::Flip {
                    account: account.into(),
                    code: code.into(),
                    on,
                },
                window,
                cx,
            );
        } else {
            self.flip(account.into(), code.into(), on, cx);
        }
    }

    fn toggle_open(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_string());
        }
        cx.notify();
    }

    /// Makes the account the first choice of chats, one place up or down.
    fn shift(&mut self, id: &str, by: i64, cx: &mut Context<Self>) {
        let Some(overview) = &self.overview else {
            return;
        };
        let mut ids: Vec<String> = overview.accounts.iter().map(|a| a.id.clone()).collect();
        let Some(at) = ids.iter().position(|a| a == id) else {
            return;
        };
        let to = (at as i64 + by).clamp(0, ids.len() as i64 - 1) as usize;
        let moved = ids.remove(at);
        ids.insert(to, moved);
        self.act(Action::Reorder { ids }, "", cx);
    }

    fn open_form(&mut self, account: Option<Account>, window: &mut Window, cx: &mut Context<Self>) {
        self.form = Some(Form::new(account, window, cx));
        cx.notify();
    }

    fn save_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else { return };
        if self.busy {
            return;
        }
        let editing = form.editing.as_ref().map(|a| a.id.clone());
        let input: AccountInput = form.input(cx);
        form.error = None;
        self.busy = true;
        self.error = None;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let result = match &editing {
                Some(id) => data::edit(&*host, id, &input).await.map(|()| None),
                None => data::add(&*host, &input).await.map(Some),
            };
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(added) => {
                        this.form = None;
                        match added {
                            Some(added) => this.added(added, "Account added.", cx),
                            None => {
                                this.note = Some("Changes saved.".into());
                                this.read(true, cx);
                            }
                        }
                    }
                    Err(error) => {
                        if let Some(form) = &mut this.form {
                            form.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn added(&mut self, added: data::Added, what: &str, cx: &mut Context<Self>) {
        self.note = Some(match &added.key_made {
            Some(name) => format!("{what} Aurora made it a chat key on Verda, named {name}."),
            None => what.to_string(),
        });
        if let Some(error) = added.key_error {
            self.error = Some(format!("{KEY_NOT_MADE} {error}"));
        }
        self.read(true, cx);
    }

    fn toggle_profiles(&mut self, cx: &mut Context<Self>) {
        if self.profiles.take().is_some() {
            cx.notify();
            return;
        }
        self.error = None;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let answer = data::cli_profiles(&*host).await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(profiles) => this.profiles = Some(profiles),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import(&mut self, profile: String, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.note = None;
        self.profiles = None;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let result = data::import_cli(&*host, &profile).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(added) => this.added(added, &format!("Added {profile}."), cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// An older custom row holding a Verda key becomes an account.
    fn move_legacy(&mut self, id: String, name: String, key: String, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.note = None;
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let host = models.host();
            let result = match data::add_from_row(&*host, &id, &name, &key).await {
                Ok(()) => models.remove_provider(&id).await,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.note = Some(format!(
                            "Moved {name}'s key in as an account and removed the old row."
                        ));
                        this.read(true, cx);
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let result = models
                .edit_provider(data::PROVIDER_ID, move |p| p.enabled = on)
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.error = Some(error);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn legacy_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows: Vec<(String, String, String)> = self.models.read(|s| {
            s.providers
                .iter()
                .filter(|p| data::is_legacy_row(p))
                .map(|p| {
                    (
                        p.id.clone(),
                        p.display_name().to_string(),
                        p.api_key.clone(),
                    )
                })
                .collect()
        });
        rows.into_iter()
            .map(|(id, name, key)| {
                let t = theme::get(cx);
                let text = format!(
                    "{name} holds a Verda key. Moving it here removes that row."
                );
                let button = ui::button(
                    SharedString::from(format!("legacy-{id}")),
                    "Move it here",
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.move_legacy(id.clone(), name.clone(), key.clone(), cx)
                }));
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.space.s3)
                    .child(div().flex_1().min_w_0().text_role(Role::Help, cx).child(text))
                    .child(button)
                    .into_any_element()
            })
            .collect()
    }

    fn totals(&self, overview: &Overview, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let line = div().flex().items_baseline().flex_wrap().gap(t.space.s4);
        if overview.totals.is_empty() {
            return line.child(parts::muted("No balance read yet", cx));
        }
        line.children(overview.totals.iter().map(|total| {
            let noun = if total.accounts == 1 {
                "account"
            } else {
                "accounts"
            };
            div()
                .flex()
                .items_baseline()
                .gap(t.space.s2)
                .child(
                    div()
                        .text_role(Role::Section, cx)
                                                .child(words::balance_text(total.amount, &total.currency)),
                )
                .child(parts::muted(
                    format!("across {} {noun}", total.accounts),
                    cx,
                ))
        }))
    }

    fn model_lines(&self, overview: &Overview, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        div()
            .flex()
            .flex_col()
            .gap(t.space.s1)
            .children(overview.catalog.iter().map(|m| {
                let text = match words::model_use(&m.code, overview) {
                    words::ModelUse::Routed {
                        first,
                        then,
                        moved_from,
                    } => {
                        let mut text = format!("{}: chats use {first}", m.name);
                        if !then.is_empty() {
                            text.push_str(&format!(", then {}", then.join(", ")));
                        }
                        if let Some(from) = moved_from {
                            text.push_str(&format!(" · moved from {from}"));
                        }
                        text
                    }
                    words::ModelUse::Off(fix) => {
                        let fix = match fix {
                            words::Fix::Here => "Turn it on in a row below.",
                            words::Fix::Full => "Verda is full for it right now.",
                            words::Fix::NeedsClientId => {
                                "Add a Client ID and Secret to an account to turn it on here."
                            }
                        };
                        format!(
                            "{}: off in every account, so chats can't use it. {fix}",
                            m.name
                        )
                    }
                    words::ModelUse::Nobody => {
                        format!(
                            "{}: no account can take chats right now. Open a row to see why.",
                            m.name
                        )
                    }
                    words::ModelUse::NotRead => {
                        format!("{}: could not be read from any account.", m.name)
                    }
                };
                parts::muted(text, cx)
            }))
    }

    fn profiles_list(&self, profiles: &[CliProfile], cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let list = div().flex().flex_col().gap(t.space.s2);
        if profiles.is_empty() {
            return list.child(parts::muted(
                "The Verda CLI has no saved sign-ins on this PC.",
                cx,
            ));
        }
        let busy = self.busy;
        list.children(profiles.iter().map(|profile| {
            let name = profile.profile.clone();
            let action = if profile.added {
                parts::muted("Already added", cx).into_any_element()
            } else {
                ui::button(
                    SharedString::from(format!("import-{name}")),
                    "Add",
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(busy)
                .on_click(cx.listener({
                    let name = name.clone();
                    move |this, _, _, cx| this.import(name.clone(), cx)
                }))
                .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(t.space.s3)
                .child(div().text_role(Role::Name, cx).child(name))
                .child(div().flex_1().child(parts::muted(
                    format!("Client ID {}", profile.client_id_hint),
                    cx,
                )))
                .child(action)
        }))
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let mut line = div().flex().items_center().flex_wrap().gap(t.space.s2);
        if !matches!(&self.form, Some(form) if form.editing.is_none()) {
            line = line.child(
                ui::button("add-account", "Add account", ui::ButtonKind::Secondary, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.open_form(None, window, cx))),
            );
        }
        let label = if self.profiles.is_some() {
            "Hide Verda CLI sign-ins"
        } else {
            "Import from Verda CLI"
        };
        line = line.child(
            ui::button("import-cli", label, ui::ButtonKind::Ghost, cx)
                .disabled(self.busy)
                .tooltip(ui::tooltip_lines("Reads the Verda CLI's saved sign-ins."))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_profiles(cx))),
        );
        line.child(div().flex_1())
            .when_some(self.overview.as_ref(), |d, overview| {
                let text = if self.loading {
                    "Reading…".into()
                } else {
                    words::read_ago(overview.read_at_ms, self.now_ms)
                };
                d.child(parts::hint(text, t.color.text_subtle, cx))
            })
    }
}

impl Render for VerdaCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let space = t.space;
        let enabled = self
            .models
            .read(|s| s.provider(data::PROVIDER_ID).is_some_and(|p| p.enabled));
        let accounts = self.overview.as_ref().map_or(0, |o| o.accounts.len());
        let refresh = ui::icon_button(
            "read-again",
            ui::Name::Retry,
            "Read every account again",
            t.control.md,
            cx,
        )
        .disabled(self.loading || self.busy)
        .on_click(cx.listener(|this, _, _, cx| this.read(true, cx)));
        let switch = ui::switch("enable-verda", enabled, "Enable Verda").on_change({
            let this = cx.entity().downgrade();
            move |on, _, cx| {
                let _ = this.update(cx, |this, cx| this.set_enabled(on, cx));
            }
        });
        let head = parts::card_head(
            data::PROVIDER_ID,
            "Verda",
            words::subtitle(accounts),
            [],
            [
                refresh.into_any_element(),
                parts::web_button(
                    "verda-console",
                    "Open the Verda console (opens in browser)",
                    data::CONSOLE_URL,
                    cx,
                ),
                switch.into_any_element(),
            ],
            cx,
        );

        let mut body = div().flex().flex_col().gap(space.s4).p(space.s4);
        body = body.children(self.legacy_rows(cx));
        if self.overview.is_none() && self.loading {
            body = body.child(parts::muted("Reading your Verda accounts…", cx));
        }
        let overview = self.overview.clone();
        if let Some(overview) = &overview {
            if !overview.accounts.is_empty() {
                body = body.child(self.totals(overview, cx));
                if !overview.not_counted.is_empty() {
                    body = body.child(parts::muted(
                        format!("Not counted: {}", overview.not_counted.join("; ")),
                        cx,
                    ));
                }
                body = body.child(self.model_lines(overview, cx));
                body = body.child(self.table(overview, cx));
            } else if !matches!(&self.form, Some(form) if form.editing.is_none()) {
                body = body.child(parts::muted(
                    "No accounts yet. Add one, or import it from the Verda CLI.",
                    cx,
                ));
            }
        }
        if matches!(&self.form, Some(form) if form.editing.is_none()) {
            body = body.child(self.form_view(cx));
        }
        if let Some(profiles) = self.profiles.clone() {
            body = body.child(self.profiles_list(&profiles, cx));
        }
        if let Some(error) = self.error.clone() {
            body = body.child(ui::inline_error(error, cx));
        }
        if let Some(note) = self.note.clone() {
            body = body.child(parts::muted(note, cx));
        }
        body = body.child(self.footer(cx));
        ui::card(cx).child(head).child(body)
    }
}
