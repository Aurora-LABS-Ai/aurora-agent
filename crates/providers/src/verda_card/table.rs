//! Accounts down, models across, balance on the right.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Asking, VerdaCard};
use crate::parts;
use crate::verda::data::{Account, CatalogModel, ModelState, Overview};
use crate::verda::words::{self, Standing, StandingTone};

/// The least the account column keeps: an account's name is what tells the
/// rows apart.
const ACCOUNT_LEAST: f32 = 0.75;

/// A column that holds a model or a balance. In a narrow panel these give way
/// (their words wrap) before the account's name does.
fn column(cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .flex_shrink(1.0)
        .w(theme::MENU_WIDTH * 0.7)
        .min_w(theme::MENU_WIDTH * 0.4)
        .gap(t.space.half)
}

/// Keeps a press on a control from also opening the row.
fn keep(child: impl IntoElement) -> Div {
    div()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(child)
}

fn tone(tone: StandingTone, cx: &App) -> Hsla {
    let c = theme::get(cx).color;
    match tone {
        StandingTone::Good => c.added,
        StandingTone::Bad => c.removed,
        StandingTone::Warn => c.warning,
        StandingTone::Quiet => c.text_subtle,
    }
}

impl VerdaCard {
    fn model_cell(
        &self,
        row: &Account,
        model: &CatalogModel,
        stopped: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx);
        let subtle = t.color.text_subtle;
        let bad = t.color.removed;
        let cell = column(cx);
        let state = row.models.iter().find(|m| m.code == model.code);
        if stopped {
            return cell.child(parts::hint("Blocked", subtle, cx));
        }
        let Some(state) = state.filter(|m| m.state != ModelState::Unknown) else {
            return cell.child(parts::hint("Not read", subtle, cx));
        };
        if state.state == ModelState::Full {
            return cell
                .child(parts::hint("Off", subtle, cx))
                .child(parts::hint("Verda is full for it", subtle, cx));
        }
        let on = state.state == ModelState::On;
        let (account, code) = (row.id.clone(), model.code.clone());
        let this = cx.entity().downgrade();
        let switch = ui::switch(
            SharedString::from(format!("flip-{account}-{code}")),
            on,
            format!("{} on {}", model.name, row.label),
        )
        .disabled(self.busy || !row.has_cloud)
        .on_change(move |next, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.pressed_switch(&account, &code, next, window, cx)
            });
        });
        let cell = cell.child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .child(keep(switch))
                .child(parts::hint(if on { "On" } else { "Off" }, subtle, cx)),
        );
        match &state.bench {
            Some(bench) => {
                let what = if bench.reason == "rate-limited" {
                    "At its limit"
                } else {
                    "Sitting out"
                };
                let back = words::until(bench.until_ms, self.now_ms)
                    .map(|u| format!(" · back {u}"))
                    .unwrap_or_default();
                cell.child(parts::hint(format!("{what}{back}"), bad, cx))
            }
            None => cell,
        }
    }

    fn account_row(
        &self,
        overview: &Overview,
        row: &Account,
        standing: &Standing,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = theme::get(cx);
        let color = t.color;
        let space = t.space;
        let id = row.id.clone();
        let open =
            self.open.contains(&row.id) || self.form.as_ref().is_some_and(|f| f.edits(&row.id));
        let stopped = words::stopped(row).is_some();
        let toggle = ui::chevron_button(
            SharedString::from(format!("open-{id}")),
            open,
            "",
            t.control.sm,
            cx,
        )
        .on_click(cx.listener({
            let id = id.clone();
            move |this, _, _, cx| this.toggle_open(&id, cx)
        }));
        let name = div()
            .flex()
            .flex_1()
            .min_w(theme::MENU_WIDTH * ACCOUNT_LEAST)
            .gap(space.s2)
            .child(keep(toggle))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Name, cx)
                            .text_role(Role::Strong, cx)
                            .child(row.label.clone()),
                    )
                    .child(parts::hint(
                        standing.text.clone(),
                        tone(standing.tone, cx),
                        cx,
                    )),
            );
        let balance = column(cx).items_end().child(match row.balance() {
            Some(balance) => div()
                .text_role(Role::Name, cx)
                .when(balance.amount < 0.0, |d| d.text_color(color.removed))
                .child(words::balance_text(balance.amount, &balance.currency)),
            None => parts::hint(
                if row.has_cloud {
                    "Not read"
                } else {
                    "Needs Client ID"
                },
                color.text_subtle,
                cx,
            ),
        });
        div()
            .id(SharedString::from(format!("account-{id}")))
            .flex()
            .items_center()
            .gap(space.s3)
            .px(space.s3)
            .py(space.s2)
            .rounded(t.radius.sm)
            .cursor_pointer()
            .hover(move |s| s.bg(color.hover))
            .active(move |s| s.bg(color.press))
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.toggle_open(&id, cx)
            }))
            .child(name)
            .children(
                overview
                    .catalog
                    .iter()
                    .map(|m| self.model_cell(row, m, stopped, cx)),
            )
            .child(balance)
    }

    /// The question under a row before a model is switched.
    fn flip_row(&self, overview: &Overview, row: &Account, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Asking::Flip { account, code, on }) = &self.asking else {
            return None;
        };
        if account != &row.id {
            return None;
        }
        let question = words::flip_question(overview, account, code, *on)?;
        let t = theme::get(cx);
        let (account, code, on) = (account.clone(), code.clone(), *on);
        let yes = ui::button(
            "flip-yes",
            if on { "Turn on" } else { "Turn off" },
            ui::ButtonKind::Primary,
            cx,
        )
        .disabled(self.busy)
        .on_click(
            cx.listener(move |this, _, _, cx| this.flip(account.clone(), code.clone(), on, cx)),
        );
        let no = ui::button("flip-no", "Cancel", ui::ButtonKind::Secondary, cx)
            .track_focus(&self.cancel)
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.asking = None;
                cx.notify();
            }));
        Some(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(t.space.s2)
                .px(t.space.s3)
                .py(t.space.s2)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(Role::Help, cx)
                        .child(question),
                )
                .child(yes)
                .child(no),
        )
    }

    pub(super) fn table(&self, overview: &Overview, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius.sm);
        let standings = words::standings(overview, self.now_ms);
        let head = div()
            .flex()
            .items_end()
            .gap(space.s3)
            .px(space.s3)
            .pb(space.s2)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(
                div()
                    .flex_1()
                    .min_w(theme::MENU_WIDTH * ACCOUNT_LEAST)
                    .child(parts::hint("Account", color.text_subtle, cx)),
            )
            .children(overview.catalog.iter().map(|m| {
                column(cx)
                    .child(parts::hint(m.name.clone(), color.text_muted, cx))
                    .when_some(words::price_line(m), |d, price| {
                        d.child(parts::hint(price, color.text_subtle, cx))
                    })
            }))
            .child(
                column(cx)
                    .items_end()
                    .child(parts::hint("Balance", color.text_subtle, cx)),
            );
        let mut table = div().flex().flex_col().child(head);
        for (index, row) in overview.accounts.iter().enumerate() {
            let standing = standings.get(&row.id).cloned().unwrap_or(Standing {
                text: String::new(),
                tone: StandingTone::Quiet,
            });
            let editing = self.form.as_ref().is_some_and(|f| f.edits(&row.id));
            let asking =
                matches!(&self.asking, Some(Asking::Flip { account, .. }) if account == &row.id);
            let mut block = div()
                .flex()
                .flex_col()
                .rounded(radius)
                // An opened row, its question and its detail are one block.
                .when(editing || asking || self.open.contains(&row.id), |d| {
                    d.bg(color.hover)
                })
                .border_b(theme::stroke::HAIRLINE)
                .border_color(color.border_subtle)
                .child(self.account_row(overview, row, &standing, cx))
                .children(self.flip_row(overview, row, cx));
            if editing {
                block = block.child(div().p(space.s3).child(self.form_view(cx)));
            } else if self.open.contains(&row.id) {
                block = block.child(self.detail(overview, row, index, cx));
            }
            table = table.child(block);
        }
        table
    }
}
