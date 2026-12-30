//! The checklist as it stood after this call.

use aurora_theme as theme;
use aurora_ui::{icon, Name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::{json, string, Draw, Shown};
use crate::work_log::model::Call;

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let result = json(call.result.as_deref())?;
    let items = result.get("items").and_then(Value::as_array)?;
    let t = theme::get(draw.cx);
    let (color, space, radius) = (t.color, t.space, t.radius);
    let rows = items.iter().enumerate().map(|(number, item)| {
        let status = string(item, "status").unwrap_or("pending");
        let done = status == "completed";
        let text = string(item, "content")
            .or_else(|| string(item, "subject"))
            .unwrap_or_default()
            .to_string();
        let mark = div()
            .flex_none()
            .size(theme::icon::MD)
            .flex()
            .items_center()
            .justify_center()
            .map(|this| match status {
                "completed" => this.child(
                    icon(Name::CheckBold)
                        .size(theme::icon::SM)
                        .text_color(color.added_quiet),
                ),
                "cancelled" => this.child(
                    icon(Name::CloseBold)
                        .size(theme::icon::SM)
                        .text_color(color.text_subtle),
                ),
                "in_progress" => this.child(div().size(space.s2).rounded(radius.pill).bg(color.accent)),
                _ => this.child(
                    div()
                        .size(space.s2)
                        .rounded(radius.pill)
                        .border(theme::stroke::HAIRLINE)
                        .border_color(color.text_subtle),
                ),
            });
        div()
            .flex()
            .items_center()
            .gap(space.s2)
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(if done { color.text_subtle } else { color.text })
                    .child(draw.text(number, text)),
            )
    });
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(space.s1)
        .text_size(t.roles.get(theme::Role::Name).size)
        .children(rows);
    Some(Shown {
        head: None,
        body: body.into_any_element(),
    })
}
