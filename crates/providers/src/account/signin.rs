//! The card of a provider you sign in to: plan and windows, the stored
//! accounts, and the ways in and out. One card for Claude Code, Codex, Cursor
//! and Antigravity; what differs is in [`signin_view`].

use std::sync::Arc;

use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::Utc;
use gpui_kit::*;
use serde_json::{json, Value};

use super::cursor_models::CursorModels;
use super::parts;
use super::sign_in_page;
use super::signin_view::{self as view, Kind};
use crate::parts as page_parts;

pub(super) enum State {
    Loading,
    SignedOut,
    Ready(Value),
    Failed(String),
}

pub struct SignInCard {
    pub(super) models: Arc<Models>,
    pub(super) provider_id: String,
    pub(super) kind: Kind,
    pub(super) state: State,
    pub(super) usage: Option<Result<Value, String>>,
    pub(super) accounts: Value,
    /// The Cursor app on this PC is signed in and can be connected.
    pub(super) app_session: bool,
    /// It is signed in, in a form Aurora cannot read.
    app_unusable: bool,
    /// Antigravity: whether the other groups are unfolded.
    show_others: bool,
    /// Where an installed Cursor app's sign-in is looked for.
    db_path: Option<String>,
    /// The accounts are folded away until asked for.
    pub(super) show_accounts: bool,
    /// What the last Codex reset answered.
    pub(super) reset_said: Option<String>,
    /// A reset that was sent and not answered for, as it was sent.
    pub(super) reset_retry: Option<Value>,
    /// Antigravity: the account's own model list.
    pub(super) catalogue: Value,
    /// Cursor only, once signed in.
    pub(super) models_list: Option<Entity<CursorModels>>,
    /// The link of a sign-in under way.
    pub(super) link: Option<String>,
    pub(super) code: Entity<ui::InputState>,
    /// A problem with the last action.
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    pub(super) look_only: bool,
    pub(super) turn: u64,
    pub(super) _typed: Subscription,
}

impl SignInCard {
    pub fn new(
        models: Arc<Models>,
        provider_id: String,
        kind: Kind,
        look_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Paste the code"));
        let typed = cx.subscribe(&code, |card, _, event: &ui::InputEvent, cx| match event {
            ui::InputEvent::PressEnter { .. } => card.finish(cx),
            ui::InputEvent::Change => cx.notify(),
            _ => {}
        });
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut card = Self {
            models,
            provider_id,
            kind,
            state: State::Loading,
            usage: None,
            accounts: Value::Null,
            app_session: false,
            app_unusable: false,
            db_path: None,
            show_others: false,
            show_accounts: false,
            reset_said: None,
            reset_retry: None,
            catalogue: Value::Null,
            models_list: None,
            link: None,
            code,
            error: None,
            busy: false,
            look_only,
            turn: 0,
            _typed: typed,
        };
        if !look_only {
            card.read(false, cx);
        }
        card
    }

    /// Status, then what an account that is signed in has.
    pub(super) fn read(&mut self, force: bool, cx: &mut Context<Self>) {
        self.models_list = None;
        self.turn += 1;
        let (turn, kind) = (self.turn, self.kind);
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let status = host.call(kind.status(), json!({})).await;
            let signed_in = matches!(&status, Ok(s) if s["signedIn"] == true);
            let still = this.update(cx, |card, cx| {
                if card.turn != turn {
                    return false;
                }
                card.app_unusable = matches!(&status, Ok(s) if s["cursorAppSessionUnusable"] == true);
                card.app_session = matches!(
                    &status,
                    Ok(s) if s["cursorAppDetected"] == true && s["cursorAppSessionUnusable"] != true
                );
                card.state = match status {
                    Ok(s) if signed_in => State::Ready(s),
                    Ok(_) => State::SignedOut,
                    Err(e) => State::Failed(e),
                };
                if !signed_in {
                    card.usage = None;
                    card.accounts = Value::Null;
                }
                cx.notify();
                signed_in
            });
            if !still.unwrap_or(false) {
                // Where an installed Cursor app would be read from, said when
                // there is no sign-in.
                if kind == Kind::Cursor {
                    if let Ok(path) = host.call("cursor_state_db_path", json!({})).await {
                        let _ = this.update(cx, |card, cx| {
                            card.db_path = path.as_str().map(str::to_string);
                            cx.notify();
                        });
                    }
                }
                return;
            }
            let accounts = match kind.accounts() {
                Some(command) => host.call(command, json!({})).await,
                None => Ok(Value::Null),
            };
            let usage = host.call(kind.usage(), json!({ "force": force })).await;
            let catalogue = match kind {
                Kind::Antigravity => host.call("antigravity_models_list", json!({})).await.ok(),
                _ => None,
            };
            let _ = this.update(cx, |card, cx| {
                if card.turn == turn {
                    match accounts {
                        Ok(list) => card.accounts = list,
                        Err(e) => card.error = Some(e),
                    }
                    card.usage = Some(usage);
                    card.catalogue = catalogue.unwrap_or(Value::Null);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Runs a command that changes the sign-in, then reads again.
    pub(super) fn act(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.busy = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = host.call(command, args).await;
            let _ = this.update(cx, |card, cx| {
                card.busy = false;
                match result {
                    Ok(_) => card.read(true, cx),
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Claude Code shows a link and takes a code; Cursor and Codex open the
    /// browser and wait.
    pub(super) fn sign_in(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        let kind = self.kind;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let (command, wait) = match kind {
                Kind::Cursor => ("cursor_auth_login_begin", Some("cursor_auth_login_wait")),
                Kind::Codex => ("codex_auth_login_begin", Some("codex_auth_login_wait")),
                Kind::Antigravity => (
                    "antigravity_auth_login_begin",
                    Some("antigravity_auth_login_wait"),
                ),
                Kind::ClaudeCode => ("claude_code_auth_begin", None),
            };
            let started = host.call(command, json!({})).await;
            let link = started.and_then(|v| {
                v.as_str()
                    .or_else(|| v["url"].as_str())
                    .map(str::to_string)
                    .ok_or_else(|| "The engine gave no sign-in link.".to_string())
            });
            let waiting = this.update(cx, |card, cx| {
                match link {
                    Ok(url) => {
                        // Only the provider's own page is handed to Windows.
                        let hosts = match kind {
                            Kind::Cursor => sign_in_page::CURSOR,
                            Kind::Antigravity => sign_in_page::ANTIGRAVITY,
                            Kind::Codex | Kind::ClaudeCode => sign_in_page::CODEX,
                        };
                        if wait.is_none() {
                            card.link = Some(url);
                        } else if sign_in_page::is_own(&url, hosts) {
                            cx.open_url(&url);
                            card.link = Some(url);
                        } else {
                            card.error = Some(sign_in_page::REFUSED.into());
                        }
                    }
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
                card.link.is_some()
            });
            let Some(wait) = wait.filter(|_| waiting.unwrap_or(false)) else {
                return;
            };
            let done = host.call(wait, json!({})).await;
            let _ = this.update(cx, |card, cx| {
                // Cancelled meanwhile: nothing to say.
                if card.link.take().is_some() {
                    match done {
                        Ok(_) => card.read(true, cx),
                        Err(e) => card.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).value().trim().to_string();
        if code.is_empty() || self.busy {
            return;
        }
        let host = self.models.host();
        self.busy = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = host
                .call("claude_code_auth_complete", json!({ "input": code }))
                .await;
            let _ = this.update(cx, |card, cx| {
                card.busy = false;
                match result {
                    Ok(_) => {
                        card.link = None;
                        card.read(true, cx);
                    }
                    Err(e) => card.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        self.link = None;
        let command = match self.kind {
            Kind::Cursor => "cursor_auth_login_cancel",
            Kind::Codex => "codex_auth_cancel_login",
            Kind::Antigravity => "antigravity_auth_cancel_login",
            Kind::ClaudeCode => "claude_code_auth_cancel",
        };
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            if let Err(e) = host.call(command, json!({})).await {
                let _ = this.update(cx, |card, cx| {
                    card.error = Some(e);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let id = self.provider_id.clone();
        cx.spawn(async move |this, cx| {
            let result = models.edit_provider(&id, move |p| p.enabled = on).await;
            let _ = this.update(cx, |card, cx| {
                card.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ask(
        &self,
        title: String,
        message: &'static str,
        action: &'static str,
        command: &'static str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: title.into(),
                message: message.into(),
                action: action.into(),
                destructive: true,
            },
            move |_, cx| {
                let args = args.clone();
                let _ = this.update(cx, |card, cx| card.act(command, args, cx));
            },
        );
    }

    fn signed_out(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let kind = self.kind;
        let mut out = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space.s3)
            .child(page_parts::muted(kind.signed_out(), cx));
        if kind == Kind::Antigravity {
            out = out.child(page_parts::muted(RISK_NOTE, cx));
        }
        if let Some(waiting) = self.waiting(cx) {
            return out.child(waiting);
        }
        if kind == Kind::Cursor {
            // What the app on this PC can or cannot do for the sign-in.
            if self.app_unusable {
                out = out.child(page_parts::muted(
                    "Your Cursor app's sign-in can't be used here. Sign in with your browser.",
                    cx,
                ));
            } else if self.app_session {
                out = out.child(page_parts::muted(
                    "Use your Cursor app's sign-in, or sign in with your browser.",
                    cx,
                ));
            }
        }
        if let Some(path) = &self.db_path {
            out = out.child(page_parts::muted(
                format!("No Cursor app found in {path}."),
                cx,
            ));
        }
        let mut row = div().flex().flex_wrap().gap(space.s2);
        if kind == Kind::Cursor && self.app_session {
            row =
                row.child(
                    ui::button("connect", "Connect Cursor", ui::ButtonKind::Secondary, cx)
                        .disabled(self.busy)
                        .on_click(cx.listener(|card, _, _, cx| {
                            card.act("cursor_auth_connect", json!({}), cx)
                        })),
                );
        }
        let start = match kind {
            Kind::ClaudeCode => Some("Sign in with Claude"),
            Kind::Cursor => Some("Sign in with browser"),
            Kind::Codex => Some("Sign in with ChatGPT"),
            Kind::Antigravity => Some("Sign in with Google"),
        };
        if let Some(label) = start {
            row = row.child(
                ui::button("sign-in", label, ui::ButtonKind::Primary, cx)
                    .on_click(cx.listener(|card, _, _, cx| card.sign_in(cx))),
            );
        }
        if let Some((command, label)) = kind.import() {
            row = row.child(
                ui::button(
                    "import",
                    if self.busy { "Importing…" } else { label },
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(self.busy)
                .on_click(cx.listener(move |card, _, _, cx| card.act(command, json!({}), cx))),
            );
        }
        out.child(row)
    }

    /// The other groups on one line, their meters behind Show.
    fn others(&self, others: &[view::Other], cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let line = others
            .iter()
            .map(|o| o.line.clone())
            .collect::<Vec<_>>()
            .join(" · ");
        let open = self.show_others;
        let mut out = div().flex().flex_col().gap(space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(div().flex_1().min_w_0().child(page_parts::muted(line, cx)))
                .child(
                    ui::button(
                        "other-groups",
                        if open { "Hide" } else { "Show" },
                        ui::ButtonKind::Ghost,
                        cx,
                    )
                    .on_click(cx.listener(|card, _, _, cx| {
                        card.show_others = !card.show_others;
                        cx.notify();
                    })),
                ),
        );
        if open {
            for meter in others.iter().flat_map(|o| &o.meters) {
                out = out.child(parts::meter(meter, cx));
            }
        }
        out
    }
}

/// Said where the choice to connect is made.
const RISK_NOTE: &str = "Google can suspend this account. Use one you can afford to lose.";

impl SignInCard {
    /// A sign-in under way: the link, and the code box or the wait.
    fn waiting(&self, cx: &mut Context<Self>) -> Option<Div> {
        let link = self.link.clone()?;
        let space = theme::get(cx).space;
        let copy = link.clone();
        let mut out = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space.s3)
            .child(
                page_parts::muted(link, cx)
                    .max_w(theme::COLUMN_WIDTH)
                    .truncate(),
            )
            .child(
                div()
                    .flex()
                    .gap(space.s2)
                    .child(
                        ui::button(
                            "copy-link",
                            "Copy sign-in link",
                            ui::ButtonKind::Secondary,
                            cx,
                        )
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                        }),
                    )
                    .child(
                        ui::button("cancel-signin", "Cancel", ui::ButtonKind::Ghost, cx)
                            .on_click(cx.listener(|card, _, _, cx| card.cancel(cx))),
                    ),
            );
        if self.kind == Kind::ClaudeCode {
            let empty = self.code.read(cx).value().trim().is_empty();
            out = out
                .child(ui::field(&self.code).width(theme::COLUMN_WIDTH))
                .child(
                    ui::button(
                        "finish-signin",
                        if self.busy {
                            "Signing in…"
                        } else {
                            "Finish sign-in"
                        },
                        ui::ButtonKind::Primary,
                        cx,
                    )
                    .disabled(self.busy || empty)
                    .on_click(cx.listener(|card, _, _, cx| card.finish(cx))),
                );
        } else {
            out = out.child(page_parts::muted("Waiting for the browser…", cx));
        }
        Some(out)
    }
}

impl Render for SignInCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(provider) = self.models.read(|s| s.provider(&self.provider_id).cloned()) else {
            return div();
        };
        let kind = self.kind;
        if self.look_only {
            return super::not_read_card(&provider.id, kind.name(), cx);
        }
        let figures = match &self.usage {
            Some(Ok(usage)) => Some(view::figures(kind, usage, Utc::now())),
            _ => None,
        };
        let subtitle = match &self.state {
            State::Loading => "Reading the account…".to_string(),
            State::SignedOut => "Signed out".into(),
            State::Failed(_) => "Could not read the sign-in".into(),
            State::Ready(status) => {
                let who = status["email"].as_str().unwrap_or("Signed in").to_string();
                match figures.as_ref().and_then(|f| f.updated.clone()) {
                    Some(updated) => format!("{who} · {updated}"),
                    None => who,
                }
            }
        };
        let t = theme::get(cx);
        let (space, size) = (t.space, t.control.md);
        let mut badges: Vec<AnyElement> = Vec::new();
        if let Some(plan) = figures.as_ref().and_then(|f| f.plan.clone()) {
            badges.push(ui::badge(plan, ui::Tone::Success, cx).into_any_element());
        }
        if matches!(&self.state, State::Ready(status) if status["canInfer"] == false) {
            badges.push(ui::badge("Can't chat", ui::Tone::Warning, cx).into_any_element());
        }
        if let Some(badge) = figures.as_ref().and_then(|f| f.badge) {
            badges.push(ui::badge(badge, ui::Tone::Warning, cx).into_any_element());
        }
        let mut actions: Vec<AnyElement> = Vec::new();
        actions.push(
            ui::icon_button("signin-refresh", ui::Name::Retry, "Read again", size, cx)
                .on_click(cx.listener(|card, _, _, cx| card.read(true, cx)))
                .into_any_element(),
        );
        let (label, url) = kind.website();
        actions.push(page_parts::web_button("signin-web", label, url, cx));
        let this = cx.entity().downgrade();
        actions.push(
            ui::switch(
                "signin-enable",
                provider.enabled,
                format!("Enable {}", kind.name()),
            )
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |card, cx| card.set_enabled(on, cx));
            })
            .into_any_element(),
        );
        let head = page_parts::card_head(&provider.id, kind.name(), subtitle, badges, actions, cx);
        let mut body = div().flex().flex_col().gap(space.s4).p(space.s4);
        if let Some(error) = self.error.clone() {
            body = body.child(ui::inline_error(error, cx));
        }
        body = match &self.state {
            State::Loading => body.child(page_parts::muted("Reading the account…", cx)),
            State::Failed(reason) => {
                let (box_, retry) = parts::failed(reason, ui::ButtonKind::Secondary, cx);
                body.child(
                    box_.child(retry.on_click(cx.listener(|card, _, _, cx| card.read(true, cx)))),
                )
            }
            State::SignedOut => body.child(self.signed_out(cx)),
            State::Ready(status) => {
                let note = status["signInAgainInDays"].as_i64().map(|d| {
                    let when = if d <= 1 {
                        "within a day".to_string()
                    } else {
                        format!("within {d} days")
                    };
                    format!(
                        "This sign-in ends {when}. Sign in to this account again to keep using it."
                    )
                });
                if let Some(note) = note {
                    body = body.child(page_parts::muted(note, cx));
                    if kind == Kind::ClaudeCode && !self.look_only {
                        body = body.child(
                            div().flex().child(
                                ui::button(
                                    "sign-in-again",
                                    "Sign in again",
                                    ui::ButtonKind::Secondary,
                                    cx,
                                )
                                .on_click(cx.listener(|card, _, _, cx| card.sign_in(cx))),
                            ),
                        );
                    }
                }
                if status["canInfer"] == false {
                    body = body.child(ui::inline_error(
                        "This sign-in has no chat access. Sign in again and allow everything it asks.",
                        cx,
                    ));
                }
                if kind == Kind::Cursor {
                    if let Some(line) = view::session_line(status) {
                        body = body.child(page_parts::muted(line, cx));
                    }
                }
                match &self.usage {
                    None => body = body.child(page_parts::muted("Reading plan usage…", cx)),
                    Some(Err(reason)) => {
                        let (box_, retry) = parts::failed(reason, ui::ButtonKind::Secondary, cx);
                        body = body.child(box_.child(
                            retry.on_click(cx.listener(|card, _, _, cx| card.read(true, cx))),
                        ));
                    }
                    Some(Ok(_)) => {
                        if let Some(f) = &figures {
                            for meter in &f.meters {
                                body = body.child(parts::meter(meter, cx));
                            }
                            for note in &f.notes {
                                body = body.child(page_parts::muted(note.clone(), cx));
                            }
                            if kind == Kind::Antigravity {
                                let picker = view::picker_tile(&self.catalogue);
                                let tiles: Vec<_> = f.tiles.iter().cloned().chain(picker).collect();
                                body = body.child(parts::tiles(&tiles, cx));
                            }
                            if !f.others.is_empty() {
                                body = body.child(self.others(&f.others, cx));
                            }
                        }
                    }
                }
                if kind == Kind::Codex {
                    let available = match &self.usage {
                        Some(Ok(u)) => u["resetCredits"]["available"].as_u64().unwrap_or(0),
                        _ => 0,
                    };
                    let account = status["accountId"].as_str().unwrap_or_default();
                    if available > 0 && !account.is_empty() {
                        body = body.child(self.resets(account.to_string(), available, cx));
                    }
                }
                if kind == Kind::Antigravity {
                    body = body.child(self.model_news(cx));
                }
                if kind == Kind::Cursor {
                    let models = self.models.clone();
                    let list = self
                        .models_list
                        .get_or_insert_with(|| cx.new(|cx| CursorModels::new(models, window, cx)));
                    body = body.child(list.clone());
                }
                if let Some(list) = self.account_list(cx) {
                    body = body.child(list);
                }
                let mut row = div().flex().flex_wrap().gap(space.s2);
                if let Some(waiting) = self.waiting(cx) {
                    body = body.child(waiting);
                } else if kind != Kind::Cursor {
                    row = row.child(
                        ui::button("add-account", "Add account", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(|card, _, _, cx| card.sign_in(cx))),
                    );
                }
                if let Some((command, label)) = kind.import() {
                    row = row.child(
                        ui::button("import", label, ui::ButtonKind::Secondary, cx)
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(move |card, _, _, cx| card.act(command, json!({}), cx)),
                            ),
                    );
                }
                let (leave, title, message, action) = if kind == Kind::Cursor {
                    (
                        "Disconnect from Aurora",
                        "Disconnect Cursor from Aurora?".to_string(),
                        "Cursor models stop working here until you sign in again.",
                        "Disconnect",
                    )
                } else {
                    (
                        "Sign out",
                        format!("Sign out of {}?", kind.name()),
                        "Aurora forgets the sign-in on this PC. Your account is not changed.",
                        "Sign out",
                    )
                };
                row = row.child(
                    ui::button("sign-out", leave, ui::ButtonKind::Ghost, cx)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |card, _, window, cx| {
                            card.ask(
                                title.clone(),
                                message,
                                action,
                                kind.sign_out(),
                                json!({}),
                                window,
                                cx,
                            )
                        })),
                );
                body.child(row)
            }
        };
        ui::card(cx).child(head).child(body)
    }
}
