//! The Agents view: running first, newest first; each row says what the agent
//! is doing or how it ended, and opens onto its recent steps.
use aurora_theme::{Role, TextRole};
use super::model::{clock, now, report_line, tokens, Agent};
use super::{Agents, VIEWS};
use crate::{Kind, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(crate) fn status_mark(agent: &Agent, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let c = t.color;
    let slot = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(theme::icon::MD);
    match agent.status.as_str() {
        "running" => slot.child(Spinner::new().xsmall().color(c.accent)),
        "failed" => slot.child(div().size(t.space.s2).rounded(t.radius.pill).bg(c.removed)),
        "killed" => slot.child(
            div()
                .size(t.space.s2)
                .rounded(t.radius.pill)
                .bg(c.text_subtle),
        ),
        _ => slot.child(div().size(t.space.s2).rounded(t.radius.pill).bg(c.added)),
    }
    .into_any_element()
}

impl Agents {
    pub fn toggle(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.open_key(&id);
        let closed = self.recall.borrow_mut().open.remove(&key);
        if !closed {
            self.recall.borrow_mut().open.insert(key);
            if let Some(child) = self.children.get(&id) {
                child.tail.scroll.scroll_to_bottom();
            }
            self.load(id, window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_tab(&self, index: usize, window: &mut Window, cx: &mut App) {
        let a = &self.rows[index];
        let mut tab = Tab::panel(Kind::Agent);
        tab.key = a.agent_id.clone();
        tab.title = a.label().into();
        tab.parent = Some(self.parent.clone());
        let _ = self.dock.update(cx, |d, cx| d.open(tab, window, cx));
    }

    pub(super) fn stop_button(&self, index: usize, cx: &Context<Self>) -> impl IntoElement {
        let a = &self.rows[index];
        let t = theme::get(cx);
        let id = a.agent_id.clone();
        let busy = self
            .children
            .get(&a.agent_id)
            .is_some_and(|c| c.stopping.is_some());
        ui::icon_button(
            ("stop-child", index),
            ui::Name::Stop,
            format!("Stop {}", a.label()),
            t.control.sm,
            cx,
        )
        .disabled(busy)
        .on_click(cx.listener(move |s, _, w, cx| {
            cx.stop_propagation();
            s.stop(id.clone(), w, cx)
        }))
    }

    fn row(&self, place: usize, index: usize, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let a = &self.rows[index];
        let child = &self.children[&a.agent_id];
        let opened = self.is_open(&a.agent_id);
        let label = a.label().to_owned();
        let task = a.description.trim().to_owned();
        let (lead, words) = match a.status.as_str() {
            "running" => (
                None,
                if child.line.trim().is_empty() {
                    "Working…".to_string()
                } else {
                    child.line.clone()
                },
            ),
            "failed" => (
                Some("Failed"),
                a.error.as_deref().unwrap_or_default().trim().to_owned(),
            ),
            "killed" => (Some("Stopped"), String::new()),
            _ => {
                let found = report_line(a.result.as_deref().unwrap_or_default());
                (
                    Some(if found.is_empty() {
                        "Finished"
                    } else {
                        "Reported"
                    }),
                    found,
                )
            }
        };
        let key = a.agent_id.clone();
        let tip = match a.model_name() {
            Some(model) => format!("{label} · {model}"),
            None => label.clone(),
        };
        // Only while they can be pressed: the name gets their room otherwise.
        // Enter opens a row, which keeps them for the keyboard.
        let acting = opened || self.hovered.as_deref() == Some(a.agent_id.as_str());
        let mut actions = div().flex().flex_none().items_center();
        if a.running() && acting {
            actions = actions.child(self.stop_button(index, cx));
        }
        if acting {
            actions = actions.child(
                div()
                    .debug_selector(move || format!("agent-tab-{place}"))
                    .child(
                        ui::icon_button(
                            ("open-child", index),
                            ui::Name::PanelRight,
                            "Open in its own tab",
                            t.control.sm,
                            cx,
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.open_tab(index, w, cx)
                        })),
                    ),
            );
        }
        let over = a.agent_id.clone();
        let head = div()
            .id(("agent-row", index))
            .debug_selector(move || format!("agent-row-{place}"))
            .flex()
            .flex_none()
            .items_start()
            .gap(t.space.s2)
            .w_full()
            .pl(t.space.s2)
            // The times stay clear of the scrollbar over the list.
            .pr(ui::scroll_gutter(cx))
            .py(t.space.s1h)
            .rounded(t.radius.md)
            .cursor_pointer()
            .on_hover(cx.listener(move |s, entered: &bool, _, cx| {
                if *entered {
                    s.hovered = Some(over.clone());
                } else if s.hovered.as_deref() == Some(over.as_str()) {
                    s.hovered = None;
                }
                cx.notify();
            }))
            .hover(|d| d.bg(c.hover))
            .active(|d| d.bg(c.press))
            .tooltip(ui::tooltip(tip))
            .tab_index(0)
            .focus_visible(|d| d.bg(c.hover))
            .on_key_down(cx.listener({
                let key = a.agent_id.clone();
                move |s, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        s.toggle(key.clone(), w, cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .on_click(cx.listener(move |s, _, w, cx| s.toggle(key.clone(), w, cx)))
            // Level with the first line of words, whatever the row's height.
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(t.control.sm.height)
                    .child(status_mark(a, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s1)
                            .h(t.control.sm.height)
                            .child(
                                div()
                                    .debug_selector(move || format!("agent-name-{place}"))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_role(Role::Strong, cx)
                                    .child(label),
                            )
                            .child(actions)
                            .child(
                                div()
                                    .debug_selector(move || format!("agent-time-{place}"))
                                    .flex_none()
                                    .text_role(Role::Quiet, cx)
                                    .text_color(c.text_muted)
                                    .child(clock(a.elapsed(now()))),
                            ),
                    )
                    .when(!task.is_empty() && task != a.label(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_role(Role::Quiet, cx)
                                .text_color(c.text_subtle)
                                .text_role(Role::Name, cx)
                    .child(task),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap(t.space.s1h)
                            .min_w_0()
                            .text_role(Role::Quiet, cx)
                            .text_role(Role::Help, cx)
                    .children(lead.map(|lead| {
                                div()
                                    .flex_none()
                                    .text_color(if a.status == "failed" {
                                        c.removed
                                    } else {
                                        c.text_muted
                                    })
                                    .child(lead)
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(c.text_muted)
                                    .child(words),
                            ),
                    ),
            );
        let mut row = div().flex().flex_col().flex_none().w_full().child(head);
        if opened {
            row = row.child(self.preview(index, cx));
        }
        row.into_any_element()
    }

    /// A finished agent opens on what it found; any other on its recent steps.
    fn preview(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let a = &self.rows[index];
        let child = &self.children[&a.agent_id];
        let summary = if a.status == "completed" {
            a.result
                .as_deref()
                .unwrap_or_default()
                .trim()
                .split("\n\n")
                .next()
                .unwrap_or_default()
                .to_owned()
        } else {
            String::new()
        };
        let mut body = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(t.space.s1h)
            .pl(t.space.s6)
            .pr(t.space.s2)
            .pb(t.space.s2);
        if let Some(e) = &child.error {
            let key = a.agent_id.clone();
            body = body.child(ui::inline_error(e.clone(), cx)).child(
                div().flex_none().child(
                    ui::button(
                        ("reload-child", index),
                        "Try again",
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.load(key.clone(), w, cx))),
                ),
            );
        }
        let calls = if summary.is_empty() {
            body = body.child(self.tail(index, &a.agent_id, a.label(), cx));
            child.tail.tool_calls().max(a.usage.tool_calls as usize)
        } else {
            body = body.child(div().text_role(Role::Quiet, cx).text_role(Role::Help, cx).child(summary));
            a.usage.tool_calls as usize
        };
        let mut facts = Vec::new();
        if calls > 0 {
            facts.push(format!(
                "{calls} tool call{}",
                if calls == 1 { "" } else { "s" }
            ));
        }
        if let Some(n) = a.context_tokens.filter(|n| *n > 0) {
            facts.push(format!("{} context", tokens(n)));
        }
        if let Some(model) = a.model_name() {
            facts.push(model.to_owned());
        }
        body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space.s1)
                .text_role(Role::Quiet, cx)
                .text_color(c.text_muted)
                .child(div().flex_1().min_w_0().child(facts.join(" · ")))
                .child(
                    ui::button(("tab", index), "Open in tab", ui::ButtonKind::Ghost, cx)
                        .xsmall()
                        .on_click(cx.listener(move |s, _, w, cx| s.open_tab(index, w, cx))),
                ),
        )
        .into_any_element()
    }

    fn list_view(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_by_key(|&i| {
            (
                !self.rows[i].running(),
                std::cmp::Reverse(self.rows[i].started_at_ms),
            )
        });
        let mut list = div()
            .id("agents")
            .debug_selector(|| "agent-list".into())
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0();
        let mut group = None;
        for (place, &index) in order.iter().enumerate() {
            let running = self.rows[index].running();
            if group != Some(running) {
                group = Some(running);
                list = list.child(
                    div()
                        .flex_none()
                        .pt(t.space.s2)
                        .pb(t.space.s1)
                        .px(t.space.s2)
                        .text_role(Role::Quiet, cx)
                        .text_role(Role::Strong, cx)
                        .text_color(t.color.text_muted)
                        .child(if running { "Running" } else { "Done" }),
                );
            }
            list = list.child(self.row(place, index, cx));
        }
        crate::fill("agents-bar", list, &self.scroll).into_any_element()
    }
}

impl Render for Agents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.card.is_some() {
            return self.card_view(cx);
        }
        let t = theme::get(cx);
        let running = self.rows.iter().filter(|a| a.running()).count();
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .px(t.space.s2)
            .gap(t.space.s2)
            .overflow_hidden()
            .text_role(Role::Name, cx)
            .bg(t.color.rail)
            .text_color(t.color.text);
        if self.only.is_none() {
            let weak = cx.weak_entity();
            let tabs = ui::tabs("agents-views", VIEWS.map(|s| (s, s)), VIEWS[self.view]).on_change(
                move |value, w, cx| {
                    if let Some(index) = VIEWS.iter().position(|name| *name == value.as_ref()) {
                        let _ = weak.update(cx, |s, cx| s.change_view(index, w, cx));
                    }
                },
            );
            root = root.child(
                div()
                    .id("agent-views")
                    .flex_none()
                    .debug_selector(|| "views".into())
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                        let step = match e.keystroke.key.as_str() {
                            "right" => 1,
                            "left" => VIEWS.len() - 1,
                            _ => return,
                        };
                        s.change_view((s.view + step) % VIEWS.len(), w, cx);
                        cx.stop_propagation();
                    }))
                    // Arrows and the wheel when the four do not fit.
                    .child(ui::scroll_row("agents-row").on(t.color.rail).child(tabs)),
            );
        }
        if let Some(e) = &self.error {
            root = root
                .child(div().flex_none().child(ui::inline_error(e.clone(), cx)))
                .child(
                    div().flex_none().child(
                        ui::button("retry", "Try again", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(|s, _, w, cx| s.refresh(w, cx))),
                    ),
                );
        }
        if self.only.is_some() {
            return root.child(self.own_view(cx));
        }
        if !self.rows.is_empty() {
            let mut counts = vec![];
            if running != 0 {
                counts.push(format!("{running} running"));
            }
            if running < self.rows.len() {
                counts.push(format!("{} done", self.rows.len() - running));
            }
            root = root.child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .px(t.space.s2)
                    .child(
                        div()
                            .text_role(Role::Group, cx)
                                                        .child(VIEWS[self.view]),
                    )
                    .child(
                        div()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_muted)
                            .child(counts.join(" · ")),
                    ),
            );
        }
        if self.rows.is_empty() {
            if self.error.is_none() {
                let words = if self.parent.is_empty() {
                    "Open a conversation to see its agents."
                } else if !self.listed {
                    ""
                } else {
                    "No sub-agents in this conversation yet. The agent starts one when a task is worth handing off; each appears here under the name it gives it."
                };
                root = root.child(
                    div()
                        .px(t.space.s2)
                        .text_color(t.color.text_muted)
                        .child(words),
                );
            }
            return root;
        }
        match self.view {
            0 => root.child(self.list_view(cx)),
            _ => root.child(self.replay_view(cx)),
        }
    }
}
