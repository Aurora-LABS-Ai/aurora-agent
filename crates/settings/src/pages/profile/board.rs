//! What the board's panels share: a panel with its heading, a line of panels
//! that wraps, a ranked list, a bar split into parts, and a small trend line.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::*;

/// A card with a heading: its name, a quiet line under it, and what switches
/// it on the right.
pub(super) fn panel(
    title: impl Into<SharedString>,
    note: impl Into<SharedString>,
    tools: Option<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    let note: SharedString = note.into();
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(t.space.s2)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .text_role(Role::Strong, cx)
                        .text_color(t.color.text)
                        .child(title.into()),
                )
                .children((!note.is_empty()).then(|| {
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(note)
                })),
        )
        .children(tools);
    ui::card(cx)
        .p(t.space.s4)
        .gap(t.space.s3)
        .child(head)
        .child(body)
}

/// Panels side by side; one that no longer fits goes onto the next line.
pub(super) fn line(cx: &App) -> Div {
    div().flex().flex_wrap().gap(theme::get(cx).space.s3)
}

/// A panel's place in a [`line`]: `share` of the room, never under `least`.
pub(super) fn place(panel: Div, share: f32, least: Pixels) -> Div {
    panel
        .flex_grow(share)
        .flex_shrink(1.0)
        .flex_basis(least)
        .min_w(least)
}

/// A sentence where a panel has nothing to draw.
pub(super) fn nothing(words: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .text_role(Role::Help, cx)
        .text_color(t.color.text_subtle)
        .child(words.into())
}

/// One row of a ranked list.
pub(super) struct Ranked {
    pub name: String,
    pub value: u64,
    /// The figure as it reads, at the end of the row.
    pub text: String,
}

/// Names with a bar each, the largest first and full; the rest read against it.
pub(super) fn ranked(id: &'static str, rows: &[Ranked], cx: &App) -> Div {
    let t = theme::get(cx);
    let most = rows.iter().map(|r| r.value).max().unwrap_or(0).max(1);
    div()
        .flex()
        .flex_col()
        .gap(t.space.s3)
        .children(rows.iter().enumerate().map(|(at, row)| {
            div()
                .flex()
                .flex_col()
                .gap(t.space.s1)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.space.s3)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_role(Role::Name, cx)
                                .text_color(t.color.text)
                                .child(row.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .text_role(Role::Quiet, cx)
                                .text_color(t.color.text_muted)
                                .child(row.text.clone()),
                        ),
                )
                .child(ui::progress(
                    (id, at),
                    row.name.clone(),
                    row.value as f32 / most as f32,
                    cx,
                ))
        }))
}

/// One whole as a thin bar of parts, each as wide as its share. A part of
/// nothing is not drawn.
pub(super) fn split(parts: &[(u64, Hsla)], cx: &App) -> Div {
    let t = theme::get(cx);
    let whole = parts.iter().map(|(n, _)| *n).sum::<u64>().max(1);
    div()
        .flex()
        .w_full()
        .h(t.space.s2)
        .gap(t.space.half)
        .children(parts.iter().filter(|(n, _)| *n > 0).map(|(n, color)| {
            div()
                .h_full()
                .w(relative(*n as f32 / whole as f32))
                .min_w(t.space.half)
                .rounded(t.radius.pill)
                .bg(*color)
        }))
}

/// A part's name beside its colour, and its figure at the end of the row.
pub(super) fn key(color: Hsla, name: &'static str, figure: String, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .items_center()
        .gap(t.space.s2)
        .child(
            div()
                .flex_none()
                .size(t.space.s2)
                .rounded(t.radius.xxs)
                .bg(color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(Role::Name, cx)
                .text_color(t.color.text)
                .child(name),
        )
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_muted)
                .child(figure),
        )
}

/// The colour under a trend line: the accent, fading out towards the floor.
pub(super) fn fade(color: &theme::Colors) -> Background {
    linear_gradient(
        180.0,
        linear_color_stop(color.accent_soft_hover, 0.0),
        linear_color_stop(color.accent.opacity(0.0), 1.0),
    )
}

/// A figure's last days as a small line with nothing around it. Quiet days
/// only: a flat line on the floor.
pub(super) fn spark(at: usize, values: &[u64], cx: &App) -> AnyElement {
    let t = theme::get(cx);
    if values.iter().all(|v| *v == 0) {
        return div()
            .w_full()
            .border_b(theme::stroke::HAIRLINE)
            .border_color(t.color.border_strong)
            .into_any_element();
    }
    let points: Vec<(SharedString, f64)> = values
        .iter()
        .enumerate()
        .map(|(day, value)| (SharedString::from(day.to_string()), *value as f64))
        .collect();
    AreaChart::new(points)
        .id(("profile-spark", at))
        .x(|point: &(SharedString, f64)| point.0.clone())
        .y(|point: &(SharedString, f64)| point.1)
        .stroke(t.color.accent)
        .fill(fade(&t.color))
        .natural()
        .x_axis(false)
        .grid(false)
        .interactive(false)
        .appear(false)
        .into_any_element()
}
