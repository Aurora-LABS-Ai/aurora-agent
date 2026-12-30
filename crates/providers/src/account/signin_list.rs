//! The stored accounts of a sign-in card: their fold, each account's windows,
//! and what can be done with one.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::json;

use super::parts;
use super::signin::SignInCard;
use super::signin_view::{self as view, Kind};
use crate::parts as page_parts;

impl SignInCard {
    pub(super) fn account_list(&self, cx: &mut Context<Self>) -> Option<Div> {
        let kind = self.kind;
        let rows = view::accounts(kind, &self.accounts);
        if rows.is_empty() && kind.import().is_none() {
            return None;
        }
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let count = format!(
            "{} {}",
            rows.len(),
            if rows.len() == 1 {
                "account"
            } else {
                "accounts"
            }
        );
        let open = self.show_accounts;
        let mut out = div().flex().flex_col().gap(space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(page_parts::hint(
                    match view::credit_summary(&self.accounts) {
                        Some(words) if kind == Kind::Codex => words,
                        _ => count,
                    },
                    color.text_muted,
                    cx,
                ))
                .child(
                    ui::button(
                        "accounts-fold",
                        if open { "Hide" } else { "Manage" },
                        ui::ButtonKind::Ghost,
                        cx,
                    )
                    .on_click(cx.listener(|card, _, _, cx| {
                        card.show_accounts = !card.show_accounts;
                        cx.notify();
                    })),
                ),
        );
        if !open {
            return Some(out);
        }
        if rows.is_empty() {
            out = out.child(page_parts::muted(
                "No accounts stored yet. Add one below: each keeps its own limits.",
                cx,
            ));
        }
        for (index, account) in rows.into_iter().enumerate() {
            let id = account.id.clone();
            let name = account.name.clone();
            let mut row = div()
                .flex()
                .items_center()
                .gap(space.s2)
                .py(space.s1)
                .border_t(theme::stroke::HAIRLINE)
                .border_color(color.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_role(Role::Name, cx).child(account.name))
                        .child(page_parts::muted(account.detail, cx))
                        .children(account.meters.iter().map(|m| parts::meter(m, cx))),
                );
            if account.resets > 0 {
                let id = account.id.clone();
                row = row.child(
                    ui::button(("reset", index), "Use a reset", ui::ButtonKind::Ghost, cx)
                        .disabled(self.busy || self.look_only)
                        .on_click(cx.listener(move |card, _, window, cx| {
                            card.offer_reset(id.clone(), window, cx)
                        })),
                );
            }
            if account.spent {
                let id = account.id.clone();
                row = row.child(
                    ui::button(("available", index), "Spent · reset", ui::ButtonKind::Ghost, cx)
                        .tooltip("Mark this account as available again")
                        .disabled(self.busy)
                        .on_click(cx.listener(move |card, _, _, cx| {
                            card.act("codex_account_clear_limit", json!({ "accountId": id }), cx)
                        })),
                );
            }
            if account.main {
                row = row.child(ui::badge("Main", ui::Tone::Success, cx));
            } else if let Some((command, key)) = kind.set_main() {
                let id = id.clone();
                row = row.child(
                    ui::button(("use", index), "Use for chats", ui::ButtonKind::Ghost, cx)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |card, _, _, cx| {
                            card.act(command, json!({ key: id }), cx)
                        })),
                );
            }
            if let Some((command, key)) = kind.remove() {
                row = row.child(
                    ui::button(("remove", index), "Remove", ui::ButtonKind::Ghost, cx)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |card, _, window, cx| {
                            card.ask(
                                format!("Remove {name}?"),
                                "Aurora forgets this sign-in. The account itself is not touched.",
                                "Remove",
                                command,
                                json!({ key: id.clone() }),
                                window,
                                cx,
                            )
                        })),
                );
            }
            out = out.child(row);
        }
        Some(out)
    }
}
