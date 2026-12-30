//! Every message up to the replay's moment, numbered, with filters; and the
//! card the other views share.
use aurora_theme::{Role, TextRole};
use super::model::moment;
use super::replay::Moment;
use super::swarm::{Kind, Msg};
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;

pub(super) fn kind_colour(kind: Kind, cx: &App) -> Hsla {
    let c = theme::get(cx).color;
    match kind {
        Kind::Question => c.warning,
        Kind::Report => c.added,
        Kind::Failed | Kind::Stopped => c.removed,
        Kind::Brief | Kind::Message | Kind::Reply => c.text_muted,
    }
}

impl Agents {
    /// Sender, receiver, kind, number and time, then the words.
    pub(super) fn card(
        &self,
        m: &Moment,
        number: usize,
        agent: usize,
        message: &Msg,
        cx: &App,
    ) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let name = self.rows[agent].label().to_owned();
        let (from, to) = if message.from_agent {
            (name, "Main agent".to_owned())
        } else {
            ("Main agent".to_owned(), name)
        };
        div()
            .debug_selector(move || format!("card-{number}"))
            .flex()
            .flex_col()
            .flex_none()
            .gap(t.space.s1)
            .p(t.space.s2)
            .rounded(t.radius.md)
            .bg(c.field)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.space.s1h)
                    .text_role(Role::Name, cx)
                    .text_color(c.text_muted)
                    .child(
                        div()
                            .text_role(Role::Strong, cx)
                            .text_color(c.text)
                            .child(from),
                    )
                    .child(format!("to {to}"))
                    .child(
                        div()
                            .text_color(kind_colour(message.kind, cx))
                            .child(format!("· {}", message.kind.label())),
                    )
                    .child(div().flex_1())
                    .child(format!("#{number} · {}", moment(m.start, message.at))),
            )
            .child(message.text.clone())
            .into_any_element()
    }

    pub(super) fn messages(&self, m: &Moment, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let mut out = Vec::new();
        let filters = ["All", "Reports", "Questions"]
            .into_iter()
            .chain(self.rows.iter().map(|a| a.label()));
        // One row, however many agents: a pill each would fill the view.
        out.push(
            ui::scroll_row("message-filters")
                .gap(t.space.s1)
                .on(c.rail)
                .show(self.replay.filter, self.rows.len())
                .children(filters.enumerate().map(|(i, label)| {
                    let kind = if self.replay.filter == i {
                        ui::ButtonKind::Secondary
                    } else {
                        ui::ButtonKind::Ghost
                    };
                    div().debug_selector(move || format!("filter-{i}")).child(
                        ui::button(("filter", i), label.to_owned(), kind, cx)
                            .xsmall()
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.replay.filter = i;
                                cx.notify();
                            })),
                    )
                }))
                .into_any_element(),
        );
        let shown: Vec<_> = m
            .sent()
            .filter(|(_, (agent, message))| match self.replay.filter {
                0 => true,
                1 => message.kind == Kind::Report,
                2 => message.kind == Kind::Question,
                n => n - 3 == *agent,
            })
            .collect();
        if shown.is_empty() {
            let words = if m.messages.is_empty() {
                "No messages yet."
            } else {
                "No messages up to this point."
            };
            out.push(
                div()
                    .text_color(c.text_muted)
                    .child(words)
                    .into_any_element(),
            );
        }
        // Only while following the run is "new" a thing to say.
        let mut seen = self.replay.seen.filter(|_| self.replay.at.is_none());
        for (number, (agent, message)) in shown {
            if seen.is_some_and(|stamp| message.at > stamp) {
                out.push(
                    div()
                        .debug_selector(|| "new-since".into())
                        .flex_none()
                        .text_role(Role::Name, cx)
                        .text_color(c.accent)
                        .text_role(Role::Quiet, cx)
                        .child("New since you looked")
                        .into_any_element(),
                );
                seen = None;
            }
            out.push(self.card(m, number + 1, *agent, message, cx));
        }
        out
    }
}
