//! The single-block layouts: facts, flow, note, bars, pairs and the rest.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{card, dotted, framed, quiet, tone_color, words};
use super::Draw;
use crate::fence::{Block, Body, Check, Node, NoteLine};

/// Label beside value, or above it when narrow. Rows share one card. A fact
/// leads with its value and names it quietly; a pair leads with its label.
fn rows(
    draw: &Draw,
    items: Vec<(&str, &str, Option<&str>)>,
    pairs: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut list = card(cx).flex().flex_col();
    let medium = theme::get(cx).roles.get(Role::Strong).weight;
    for (at, (label, value, caption)) in items.into_iter().enumerate() {
        let label = if pairs {
            let inner = words(draw, label, window, cx);
            div().min_w_0().font_weight(medium).child(inner)
        } else {
            quiet(draw, label, window, cx).font_weight(medium)
        };
        let value = if pairs {
            let inner = words(draw, value, window, cx);
            let muted = theme::get(cx).color.text_muted;
            div().min_w_0().text_color(muted).child(inner)
        } else {
            let inner = words(draw, value, window, cx);
            div().min_w_0().font_weight(medium).child(inner)
        };
        let caption = caption.map(|c| quiet(draw, c, window, cx));
        let t = theme::get(cx);
        let right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(value)
            .when_some(caption, |d, c| d.child(c));
        let mut row = div()
            .flex()
            .gap(t.space.s3)
            .px(t.space.s3)
            .py(t.space.s2)
            .when(at > 0, |d| {
                d.border_t(theme::stroke::HAIRLINE)
                    .border_color(t.color.border_subtle)
            });
        row = if draw.narrow() {
            row.flex_col().gap(t.space.half)
        } else {
            row
        };
        let left = if draw.narrow() {
            label
        } else {
            label.w(draw.width * 0.28).flex_none()
        };
        list = list.child(row.child(left).child(right));
    }
    list
}

fn bars(draw: &Draw, bars: &[crate::fence::Bar], window: &mut Window, cx: &mut App) -> Div {
    let t = theme::get(cx).clone();
    let mut list = div().flex().flex_col().w_full().gap(t.space.s2);
    for bar in bars {
        let label = words(draw, &bar.label, window, cx);
        let amount = dotted(bar.tone, bar.shown.clone().into_any_element(), cx);
        let caption = bar.caption.as_deref().map(|c| quiet(draw, c, window, cx));
        let share = if bar.max > 0.0 {
            (bar.value / bar.max).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let fill = bar
            .tone
            .map_or(t.color.accent, |tone| tone_color(tone, &t.color));
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(t.space.s1)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(t.space.s3)
                        .child(div().min_w_0().child(label))
                        .child(
                            div()
                                .flex_none()
                                .text_color(t.color.text_muted)
                                .child(amount),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(t.space.s1)
                        .rounded(t.radius.pill)
                        .bg(t.color.border_strong)
                        .child(
                            div()
                                .h_full()
                                .w(relative(share))
                                .rounded(t.radius.pill)
                                .bg(fill),
                        ),
                )
                .when_some(caption, |d, c| d.child(c)),
        );
    }
    list
}

/// A table: a header row and rows of equal columns, or one block per row when
/// there is no room for them.
fn table(
    draw: &Draw,
    header: Vec<&str>,
    body: Vec<Vec<&str>>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut list = card(cx).flex().flex_col();
    let stacked = draw.narrow() && header.len() > 2;
    if !stacked {
        let cells: Vec<Div> = header
            .iter()
            .map(|h| quiet(draw, h, window, cx).flex_1())
            .collect();
        let t = theme::get(cx);
        list = list.child(
            div()
                .flex()
                .gap(t.space.s3)
                .px(t.space.s3)
                .py(t.space.s2)
                .children(cells),
        );
    }
    for (at, row) in body.into_iter().enumerate() {
        let cells: Vec<Div> = row
            .iter()
            .enumerate()
            .map(|(column, value)| {
                let value = words(draw, value, window, cx);
                let cell = div().flex_1().min_w_0();
                if stacked && column > 0 {
                    let name = quiet(draw, header[column], window, cx);
                    cell.child(name).child(value)
                } else {
                    cell.child(value)
                }
            })
            .collect();
        let t = theme::get(cx);
        let line = div()
            .flex()
            .gap(t.space.s3)
            .px(t.space.s3)
            .py(t.space.s2)
            .when(at > 0 || !stacked, |d| {
                d.border_t(theme::stroke::HAIRLINE)
                    .border_color(t.color.border_subtle)
            });
        let line = if stacked {
            line.flex_col().gap(t.space.s1)
        } else {
            line
        };
        list = list.child(line.children(cells));
    }
    list
}

fn tree(
    draw: &Draw,
    nodes: &[Node],
    depth: usize,
    out: &mut Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    for node in nodes {
        let title = words(draw, &node.title, window, cx);
        let caption = node.caption.as_deref().map(|c| quiet(draw, c, window, cx));
        let t = theme::get(cx);
        out.push(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space.s2)
                .pl(t.space.s5 * depth as f32)
                .child(title)
                .when_some(caption, |d, c| d.child(c))
                .into_any_element(),
        );
        tree(draw, &node.children, depth + 1, out, window, cx);
    }
}

/// A checklist or timeline line: a mark at the left, words, detail.
fn line(
    draw: &Draw,
    mark: AnyElement,
    title: &str,
    caption: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let title = words(draw, title, window, cx);
    let caption = caption.map(|c| quiet(draw, c, window, cx));
    let t = theme::get(cx);
    div()
        .flex()
        .gap(t.space.s2h)
        .child(mark)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(t.roles.get(Role::Strong).weight).child(title))
                .when_some(caption, |d, c| d.child(c)),
        )
}

fn check_mark(status: Check, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let (name, color) = match status {
        Check::Done => (Some(ui::Name::Check), t.color.added),
        Check::Blocked => (Some(ui::Name::Close), t.color.removed),
        Check::Doing => (None, t.color.accent),
        Check::Todo => (None, t.color.border_strong),
    };
    let slot = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(theme::icon::LG);
    match name {
        Some(name) => slot.child(ui::icon(name).size(theme::icon::MD).text_color(color)),
        None => slot.child(
            div()
                .size(t.space.s2)
                .rounded(t.radius.pill)
                .border(theme::stroke::THICK)
                .border_color(color),
        ),
    }
    .into_any_element()
}

fn stack(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(theme::get(cx).space.s2)
}

pub(crate) fn block(
    draw: &Draw,
    id: &str,
    block: &Block,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (title, body): (&str, AnyElement) = match &block.body {
        Body::Facts { title, facts } => {
            let items = facts
                .iter()
                .map(|f| (f.label.as_str(), f.value.as_str(), f.caption.as_deref()))
                .collect();
            (title, rows(draw, items, false, window, cx).into_any_element())
        }
        Body::Pairs { title, pairs } => {
            let items = pairs
                .iter()
                .map(|p| (p.label.as_str(), p.value.as_str(), None))
                .collect();
            (title, rows(draw, items, true, window, cx).into_any_element())
        }
        Body::Flow { steps } => ("", super::steps::flow(draw, steps, window, cx).into_any_element()),
        Body::Note { title, lines } => {
            let mut list = stack(cx);
            for line in lines {
                list = match line {
                    NoteLine::Pair { label, value } => {
                        let label = quiet(draw, label, window, cx);
                        let value = words(draw, value, window, cx);
                        list.child(div().flex().flex_col().child(label).child(value))
                    }
                    NoteLine::Text(text) => list.child(words(draw, text, window, cx)),
                };
            }
            let t = theme::get(cx);
            let boxed = card(cx).p(t.space.s3).child(list);
            (title, boxed.into_any_element())
        }
        Body::Bars { title, bars: all } => (title, bars(draw, all, window, cx).into_any_element()),
        Body::Compare {
            title,
            heading,
            options,
            rows,
        } => {
            let header = std::iter::once(heading)
                .chain(options)
                .map(String::as_str)
                .collect();
            let body = rows
                .iter()
                .map(|r| {
                    std::iter::once(&r.label)
                        .chain(&r.values)
                        .map(String::as_str)
                        .collect()
                })
                .collect();
            (title, table(draw, header, body, window, cx).into_any_element())
        }
        Body::Checklist { title, items } => {
            let mut list = stack(cx);
            for item in items {
                let mark = check_mark(item.status, cx);
                let row = line(draw, mark, &item.title, item.caption.as_deref(), window, cx);
                let t = theme::get(cx);
                list = list.child(
                    row.child(
                        div()
                            .flex_none()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_muted)
                            .child(item.status.label()),
                    ),
                );
            }
            (title, list.into_any_element())
        }
        Body::Timeline { title, items } => {
            let mut list = stack(cx);
            let medium = theme::get(cx).roles.get(Role::Strong).weight;
            for item in items {
                let when = quiet(draw, &item.when, window, cx)
                    .font_weight(medium)
                    .flex_none()
                    .w(draw.width * 0.2)
                    .into_any_element();
                list = list.child(line(
                    draw,
                    when,
                    &item.title,
                    item.caption.as_deref(),
                    window,
                    cx,
                ));
            }
            (title, list.into_any_element())
        }
        Body::Tree { title, nodes } => {
            let mut lines = Vec::new();
            tree(draw, nodes, 0, &mut lines, window, cx);
            (title, stack(cx).children(lines).into_any_element())
        }
        // A report has its own heading and frame.
        Body::Report { spec } => {
            return match spec {
                Some(spec) => {
                    super::report::report(draw, &crate::report::read(spec), window, cx)
                }
                None => div().into_any_element(),
            };
        }
    };
    div()
        .id(SharedString::from(id.to_string()))
        .w_full()
        .child(framed(draw, title, None, body, window, cx))
        .into_any_element()
}
