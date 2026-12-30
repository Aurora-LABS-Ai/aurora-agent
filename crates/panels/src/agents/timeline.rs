//! One lane per agent across the run's time: when it ran, how it ended, and a
//! mark for every message. The replay's moment is a line across every lane.
use aurora_theme::{Role, TextRole};
use super::list::status_mark;
use super::messages::kind_colour;
use super::model::{moment, State};
use super::replay::Moment;
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

fn bar_colour(state: State, cx: &App) -> Hsla {
    let c = theme::get(cx).color;
    match state {
        State::Failed => c.removed_soft,
        State::Running => c.accent_soft,
        _ => c.field_on,
    }
}

impl Agents {
    pub(super) fn timeline(&self, m: &Moment, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let name_width = theme::DOCK_TAB_MAX_WIDTH / 2.;
        let mark = theme::icon::SM;
        let lane = |lead: AnyElement, label: String, tip: String, id: usize| {
            div()
                .id(("lane-name", id))
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s1h)
                .w(name_width)
                .tooltip(ui::tooltip(tip))
                .child(lead)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_role(Role::Name, cx)
                        .child(label),
                )
        };
        let cursor = || {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(m.share(m.at)))
                .w(theme::stroke::HAIRLINE)
                .bg(c.text)
        };
        let track = || div().relative().flex_1().min_w_0().h(t.control.sm.height);
        let band = |from: f32, to: f32, colour: Hsla| {
            div()
                .absolute()
                .left(relative(from))
                .w(relative((to - from).max(0.)))
                .top(t.space.s1h)
                .bottom(t.space.s1h)
                .rounded(t.radius.xs)
                .bg(colour)
        };
        let any = self.rows.iter().any(|a| a.state(m.at) == State::Running);
        let slot = div().size(theme::icon::MD).flex_none();
        let mut lanes = div().flex().flex_col().flex_none().child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .child(lane(
                    slot.into_any_element(),
                    "Main agent".into(),
                    "Main agent".into(),
                    usize::MAX,
                ))
                .child(
                    track()
                        .child(band(
                            0.,
                            m.share(m.at),
                            bar_colour(
                                if any {
                                    State::Running
                                } else {
                                    State::Completed
                                },
                                cx,
                            ),
                        ))
                        .child(cursor()),
                ),
        );
        for (i, a) in self.rows.iter().enumerate() {
            let state = a.state(m.at);
            let tip = match a.model_name() {
                Some(model) => format!("{} · {model}", a.label()),
                None => a.label().to_owned(),
            };
            let mut row = track();
            if state != State::NotStarted {
                let until = a.ended_at_ms.map_or(m.at, |end| end.min(m.at));
                row = row.child(band(
                    m.share(a.started_at_ms),
                    m.share(until),
                    bar_colour(state, cx),
                ));
            }
            row = row.child(cursor());
            for (n, (_, message)) in m
                .sent()
                .filter(|(_, (agent, _))| *agent == i)
                .map(|(n, x)| (n, x))
            {
                let at = message.at;
                let chosen = message.id.clone();
                let colour = kind_colour(message.kind, cx);
                // What the main agent sent is an outline; what came back is filled.
                let dot = div()
                    .size(mark)
                    .rounded(t.radius.pill)
                    .border(theme::stroke::THICK)
                    .border_color(colour);
                let dot = if message.from_agent {
                    dot.bg(colour)
                } else {
                    dot.bg(c.rail)
                };
                let name = format!(
                    "{} · {} · {}",
                    message.kind.label(),
                    moment(m.start, at),
                    message.text
                );
                row = row.child(
                    div()
                        .id(("dot", n))
                        .debug_selector(move || format!("dot-{n}"))
                        .absolute()
                        .left(relative(m.share(at)))
                        .top(t.space.s1h)
                        .ml(-mark / 2.)
                        .cursor_pointer()
                        .tooltip(ui::tooltip(name))
                        .child(dot)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.replay.chosen = Some(chosen.clone());
                            s.seek(at, cx);
                        })),
                );
            }
            lanes = lanes.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .child(lane(status_mark(a, cx), a.label().to_owned(), tip, i))
                    .child(row),
            );
        }
        // The run's start, middle and end.
        let scale = div()
            .flex()
            .flex_none()
            .gap(t.space.s2)
            .child(div().w(name_width))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_between()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_subtle)
                    .children(
                        [m.start, (m.start + m.end) / 2, m.end]
                            .map(|at| div().child(moment(m.start, at))),
                    ),
            );
        let mut out = vec![lanes.into_any_element(), scale.into_any_element()];
        let sent: Vec<_> = m.sent().collect();
        let shown = self
            .replay
            .chosen
            .as_ref()
            .and_then(|id| sent.iter().find(|(_, (_, x))| x.id == *id))
            .or_else(|| sent.last());
        if let Some((number, (agent, message))) = shown {
            out.push(self.card(m, number + 1, *agent, message, cx));
        }
        out
    }
}
