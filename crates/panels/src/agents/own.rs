//! One agent's own tab: its whole conversation, read only, and a footer that
//! says who controls it or how it ended.
use aurora_theme::{Role, TextRole};
use super::list::status_mark;
use super::model::{clock, now, tokens};
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

impl Agents {
    pub(super) fn own_view(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let note = |words: &str| {
            div()
                .flex_1()
                .px(t.space.s2)
                .text_color(c.text_muted)
                .child(words.to_owned())
                .into_any_element()
        };
        let Some(a) = self.rows.first() else {
            return note(if self.error.is_some() {
                ""
            } else if self.listed {
                "This agent’s transcript could not be found."
            } else {
                "Loading…"
            });
        };
        let child = &self.children[&a.agent_id];
        let body = if let Some(error) = &child.error {
            let key = a.agent_id.clone();
            div()
                .flex_1()
                .px(t.space.s2)
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .child(ui::inline_error(error.clone(), cx))
                .child(
                    div().child(
                        ui::button("reload-own", "Try again", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(move |s, _, w, cx| s.load(key.clone(), w, cx))),
                    ),
                )
                .into_any_element()
        } else if let Some(view) = &child.view {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(view.clone())
                .into_any_element()
        } else {
            note(if child.loaded {
                "No messages yet."
            } else {
                "Loading…"
            })
        };
        let calls = (a.usage.tool_calls as usize).max(child.tail.tool_calls());
        let outcome = match a.status.as_str() {
            "running" => "Controlled by the parent",
            "failed" => "Failed",
            "killed" => "Stopped",
            _ => "Finished",
        };
        let mut facts = vec![outcome.to_string()];
        if !a.agent_type.is_empty() {
            facts.push(a.agent_type.clone());
        }
        facts.push(format!(
            "{calls} tool call{}",
            if calls == 1 { "" } else { "s" }
        ));
        let used = a.usage.input_tokens + a.usage.output_tokens;
        if !a.running() && used > 0 {
            facts.push(format!("{} tokens", tokens(used)));
        }
        facts.push(clock(a.elapsed(now())));
        let mut foot = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s2)
            .py(t.space.s1h)
            .border_t(theme::stroke::HAIRLINE)
            .border_color(c.border)
            .text_role(Role::Quiet, cx)
            .text_color(c.text_muted)
            .child(status_mark(a, cx))
            .child(div().flex_1().min_w_0().child(facts.join(" · ")));
        foot = if a.running() {
            foot.child(
                div()
                    .debug_selector(|| "own-stop".into())
                    .child(self.stop_button(0, cx)),
            )
        } else {
            foot.child(div().child("The parent can send it more work"))
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .px(t.space.s2)
                    .pt(t.space.s2)
                    .truncate()
                    .text_role(Role::Strong, cx)
                    .child(a.label().to_owned()),
            )
            .child(body)
            .child(foot)
            .into_any_element()
    }
}
