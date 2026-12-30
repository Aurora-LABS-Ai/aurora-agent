//! An opened account: what needs a look, its keys, limits, use and actions
//! (`VerdaAccountDetail.tsx`).

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use super::{Asking, VerdaCard};
use crate::parts;
use crate::verda::data::{self, Account, Action, ApiKey, Overview};
use crate::verda::words;

/// A name on the left, what it says on the right.
fn field(name: &'static str, value: impl IntoElement, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .gap(t.space.s4)
        .child(
            div()
                .flex_none()
                .w(theme::MENU_WIDTH * 0.5)
                .child(parts::hint(name, t.color.text_subtle, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_role(Role::Name, cx)
                .child(value),
        )
}

impl VerdaCard {
    fn button(
        &self,
        id: String,
        label: &'static str,
        kind: ui::ButtonKind,
        cx: &mut Context<Self>,
        press: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui_kit::component::button::Button {
        ui::button(SharedString::from(id), label, kind, cx)
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
    }

    /// The way out of a question; it takes the keyboard when the question shows.
    fn keep_button(
        &self,
        id: String,
        cx: &mut Context<Self>,
    ) -> gpui_kit::component::button::Button {
        ui::button(
            SharedString::from(id),
            "Keep",
            ui::ButtonKind::Secondary,
            cx,
        )
        .track_focus(&self.cancel)
        .on_click(cx.listener(|this, _, _, cx| {
            this.asking = None;
            cx.notify();
        }))
    }

    fn key_line(&self, row: &Account, key: &ApiKey, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let subtle = t.color.text_subtle;
        let gap = t.space.s2;
        let shown = if key.label.is_empty() {
            "No name".to_string()
        } else {
            key.label.clone()
        };
        let mut line = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(gap)
            .child(div().child(shown))
            .child(
                div()
                    .font_family(t.code_font.clone())
                    .text_color(subtle)
                    .child(key.masked_key.clone()),
            );
        if key.used_by_aurora {
            return line.child(parts::hint("Aurora uses this", subtle, cx));
        }
        line = line.child(parts::hint(
            words::key_date(&key.created_at, self.now_ms),
            subtle,
            cx,
        ));
        let asking = Asking::DeleteKey {
            account: row.id.clone(),
            key: key.id.clone(),
        };
        if self.asking.as_ref() == Some(&asking) {
            let name = if key.label.is_empty() {
                key.masked_key.clone()
            } else {
                key.label.clone()
            };
            let action = Action::DeleteKey {
                id: row.id.clone(),
                key_id: key.id.clone(),
            };
            let delete = self.button(
                format!("delete-yes-{}", key.id),
                "Delete key",
                ui::ButtonKind::Destructive,
                cx,
                move |this, _, cx| {
                    this.act(
                        action.clone(),
                        format!("Deleted the key {name} on Verda."),
                        cx,
                    )
                },
            );
            line.child(div().child("Delete it on Verda? Anything else using this key stops."))
                .child(delete)
                .child(self.keep_button(format!("delete-no-{}", key.id), cx))
        } else {
            let ask = self.button(
                format!("delete-{}", key.id),
                "Delete",
                ui::ButtonKind::Danger,
                cx,
                move |this, window, cx| this.ask(asking.clone(), window, cx),
            );
            line.child(ask)
        }
    }

    fn keys(&self, row: &Account, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let subtle = t.color.text_subtle;
        let space = t.space;
        let keys = row.cloud.as_ref().and_then(|c| c.api_keys.clone());
        let mut list = div().flex().flex_col().gap(space.s1);
        match &keys {
            Some(keys) if keys.is_empty() => {
                list = list.child(parts::muted("This account has no chat keys on Verda.", cx));
            }
            Some(keys) => {
                list = list.children(keys.iter().map(|k| self.key_line(row, k, cx)));
            }
            None if row.has_cloud => {
                list = list.child(parts::muted("Verda's key list was not read.", cx))
            }
            None => {
                if let Some(hint) = &row.key_hint {
                    list = list.child(
                        div()
                            .flex()
                            .gap(space.s2)
                            .child(hint.clone())
                            .child(parts::hint("Aurora uses this", subtle, cx)),
                    );
                }
            }
        }
        if row.has_cloud {
            let id = row.id.clone();
            let label = row.label.clone();
            let new = self.button(format!("new-key-{id}"), "New key", ui::ButtonKind::Secondary, cx, move |this, _, cx| {
                this.act(
                    Action::NewKey { id: id.clone() },
                    format!("{label} has a new chat key. The old one is still on Verda."),
                    cx,
                )
            });
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .child(new)
                    .child(parts::hint("· Aurora switches to it", subtle, cx)),
            );
        }
        list
    }

    fn actions(
        &self,
        overview: &Overview,
        row: &Account,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let gap = t.space.s2;
        let count = overview.accounts.len();
        let mut line = div().flex().items_center().flex_wrap().gap(gap);
        if !row.is_main && row.has_key {
            let (id, label) = (row.id.clone(), row.label.clone());
            line = line.child(self.button(
                format!("main-{id}"),
                "Use for chats",
                ui::ButtonKind::Secondary,
                cx,
                move |this, _, cx| {
                    this.act(
                        Action::SetMain { id: id.clone() },
                        format!("Chats now start on {label}."),
                        cx,
                    )
                },
            ));
        }
        if index > 0 {
            let id = row.id.clone();
            line = line.child(
                self.button(
                    format!("up-{id}"),
                    "Move up",
                    ui::ButtonKind::Ghost,
                    cx,
                    move |this, _, cx| this.shift(&id, -1, cx),
                )
                .tooltip("Try this account earlier when chats move"),
            );
        }
        if index + 1 < count {
            let id = row.id.clone();
            line = line.child(
                self.button(
                    format!("down-{id}"),
                    "Move down",
                    ui::ButtonKind::Ghost,
                    cx,
                    move |this, _, cx| this.shift(&id, 1, cx),
                )
                .tooltip("Try this account later when chats move"),
            );
        }
        let edit = row.clone();
        line = line.child(self.button(
            format!("edit-{}", row.id),
            "Edit login",
            ui::ButtonKind::Ghost,
            cx,
            move |this, window, cx| this.open_form(Some(edit.clone()), window, cx),
        ));
        line = line.child(
            ui::button(
                SharedString::from(format!("console-{}", row.id)),
                "Open in Verda (opens in browser)",
                ui::ButtonKind::Ghost,
                cx,
            )
            .on_click(|_, window, cx| ui::open_link(data::CONSOLE_URL, window, cx)),
        );
        let asking = Asking::Remove {
            account: row.id.clone(),
        };
        if self.asking.as_ref() == Some(&asking) {
            let (id, label) = (row.id.clone(), row.label.clone());
            let yes = self.button(
                format!("remove-yes-{id}"),
                "Remove",
                ui::ButtonKind::Destructive,
                cx,
                move |this, _, cx| {
                    this.act(
                        Action::Remove { id: id.clone() },
                        format!("Removed {label}."),
                        cx,
                    )
                },
            );
            line.child(parts::muted(
                format!(
                    "Remove {} from Aurora? Your Verda account is not changed.",
                    row.label
                ),
                cx,
            ))
            .child(yes)
            .child(self.keep_button(format!("remove-no-{}", row.id), cx))
        } else {
            line.child(self.button(
                format!("remove-{}", row.id),
                "Remove",
                ui::ButtonKind::Danger,
                cx,
                move |this, window, cx| this.ask(asking.clone(), window, cx),
            ))
        }
    }

    pub(super) fn detail(
        &self,
        overview: &Overview,
        row: &Account,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let space = t.space;
        let issues = words::problems(row, overview, self.now_ms);
        let sitting_out =
            !row.account_benches.is_empty() || row.models.iter().any(|m| m.bench.is_some());
        let limits = words::limits(row, overview);
        let live = row
            .live_limits
            .iter()
            .find_map(|l| Some((l.remaining_requests?, l.limit_requests?)));
        let mut out = div()
            .flex()
            .flex_col()
            .gap(space.s3)
            .px(space.s3)
            .py(space.s3);
        if let Some(email) = &row.email {
            out = out.child(field("Email", div().child(email.clone()), cx));
        }
        if !issues.is_empty() {
            let mut list = div()
                .flex()
                .flex_col()
                .gap(space.s1)
                .children(issues.into_iter().map(|i| div().child(i)));
            if sitting_out {
                let (id, label) = (row.id.clone(), row.label.clone());
                list = list.child(div().flex().child(self.button(
                    format!("retry-{id}"),
                    "Try it again now",
                    ui::ButtonKind::Primary,
                    cx,
                    move |this, _, cx| {
                        this.act(
                            Action::Retry { id: id.clone() },
                            format!("{label} can take chats again."),
                            cx,
                        )
                    },
                )));
            }
            out = out.child(field("Needs a look", list, cx));
        }
        out = out.child(field("Chat keys", self.keys(row, cx), cx));
        if limits.is_some() || live.is_some() {
            let mut list = div().flex().flex_col().gap(space.s1);
            if let Some((now, next)) = limits {
                list = list.child(div().child(now));
                if let Some(next) = next {
                    list = list.child(parts::muted(next, cx));
                }
            }
            if let Some((left, of)) = live {
                list =
                    list.child(div().child(format!("{left} of {of} requests left this minute.")));
            }
            out = out.child(field("Limits", list, cx));
        }
        if let Some(usage) = row.cloud.as_ref().and_then(|c| c.usage.as_ref()) {
            out = out.child(field(
                "Last 30 days",
                div().child(words::usage_line(usage)),
                cx,
            ));
        }
        out.child(self.actions(overview, row, index, cx))
    }
}
