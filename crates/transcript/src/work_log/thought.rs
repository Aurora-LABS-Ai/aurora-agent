//! A thought, quieter than a step (`AgentThinkingBlock.tsx`): a chevron, the
//! word, how long it took riding on a hairline. Opened, its words stand between
//! two hairlines with nothing behind them.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::worked;
use super::steps::{live_words, unfolding, Opened, Toggle};
use super::viewport::{note_row, Child, Viewport};

pub(crate) fn thought(
    id: &str,
    duration_ms: Option<i64>,
    live: bool,
    opened: Option<Opened>,
    width: Pixels,
    toggle: Toggle,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    let id = id.to_string();
    let rule = |from: Hsla, to: Hsla| {
        div()
            .h(theme::stroke::HAIRLINE)
            .opacity(theme::opacity::RULE)
            .bg(linear_gradient(
                90.0,
                linear_color_stop(from, 0.0),
                linear_color_stop(to, 1.0),
            ))
    };
    let head = div()
        .id(SharedString::from(format!("step:{id}")))
        .debug_selector({
            let id = id.clone();
            move || format!("step-{id}")
        })
        .group("thought")
        .relative()
        .children(opened.as_ref().map(|opened| note_row(&opened.scroll)))
        .flex()
        .items_center()
        .gap(space.s1h)
        .w(width)
        // As tall as a step, so the spine meets both at the same height.
        .h(t.control.md.height)
        .px(space.s1)
        .text_role(Role::Name, cx)
        .text_color(color.text_subtle)
        .cursor_pointer()
        // No pressed look: a quieter one took the light away for as long as the
        // button was held, and every click blinked.
        .hover(|this| this.text_color(color.text))
        .child(aurora_ui::chevron(
            SharedString::from(format!("arrow:{id}")),
            opened.as_ref().is_some_and(Opened::is_open),
        ))
        .child(div().flex_none().map(|this| {
            if live {
                this.child(live_words(&id, "Thinking…".into(), cx))
            } else {
                this.child("Thought")
            }
        }))
        .when_some(duration_ms.map(worked), |this, time| {
            // At a fixed distance, so the times of a turn stand in one column.
            this.child(rule(color.border_strong, color.border).flex_none().w(theme::RULE_LEAD))
                .child(div().flex_none().child(time))
        })
        .child(rule(color.border_strong, color.border_strong.opacity(0.0)).flex_1())
        .on_click({
            let id = id.clone();
            move |_, window, cx| toggle(&id, window, cx)
        });

    div()
        .flex()
        .flex_col()
        .w(width)
        .child(head)
        .when_some(opened, |this, opened| {
            let body = div()
                .debug_selector({
                    let id = id.clone();
                    move || format!("result-text-{id}")
                })
                .w_full()
                .child(opened.body)
                .into_any_element();
            let unfold = opened.unfold.clone();
            this.child(unfolding(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("result-{id}")
                    })
                    .child(Viewport {
                        children: vec![Child {
                            id: id.clone(),
                            element: body,
                        }],
                        own: 1,
                        line: color.border_strong,
                        both_sides: true,
                        scroll: opened.scroll,
                        width,
                        limit: theme::BLOCK_MAX_HEIGHT,
                        padding: Edges {
                            top: space.s1,
                            right: space.s3,
                            bottom: space.s1,
                            left: space.s3,
                        },
                        gap: px(0.0),
                        wheel: true,
                        fold: None,
                        closed: false,
                        backdrop: color.conversation,
                        take_over: opened.take_over,
                    }),
                unfold,
                width,
                cx,
            ))
        })
        .into_any_element()
}
