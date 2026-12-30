//! A flow: numbered steps read left to right, as many to a row as can be read,
//! joined by a line. Every step says all of itself; nothing waits for a click.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{card, quiet, words};
use super::Draw;
use crate::fence::Item;

/// The step's number on a quiet disc. Its size follows the text in it.
fn number(at: usize, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(t.roles.get(Role::Label).size * 1.75)
        .rounded(t.radius.pill)
        .bg(t.color.quiet)
        .text_role(Role::Label, cx)
        .text_color(t.color.text_muted)
        .child((at + 1).to_string())
}

/// What a step says: one item, or one under another where the way splits.
fn says(draw: &Draw, items: &[Item], window: &mut Window, cx: &mut App) -> Div {
    let gap = theme::get(cx).space.s2;
    let mut all = div().flex().flex_col().flex_1().min_w_0().gap(gap);
    for item in items {
        let title = words(draw, &item.title, window, cx);
        let caption = item.caption.as_deref().map(|c| quiet(draw, c, window, cx));
        let t = theme::get(cx);
        all = all.child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(t.space.half)
                .child(div().font_weight(t.roles.get(Role::Section).weight).child(title))
                .children(caption),
        );
    }
    all
}

/// Names only: one line of them that wraps.
fn names(draw: &Draw, steps: &[Vec<Item>], window: &mut Window, cx: &mut App) -> Div {
    let t = theme::get(cx).clone();
    let mut line = div().flex().flex_wrap().items_center().gap(t.space.s2);
    for (at, items) in steps.iter().enumerate() {
        let mut said: Vec<AnyElement> = Vec::new();
        for item in items {
            if !said.is_empty() {
                said.push(div().text_color(t.color.text_subtle).child("or").into_any_element());
            }
            said.push(words(draw, &item.title, window, cx));
        }
        line = line.child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .min_w_0()
                .when(at > 0, |d| {
                    // With the step it leads to, so no row ends on an arrow.
                    d.child(ui::icon(ui::Name::ChevronRight).size(theme::icon::SM).text_color(t.color.text_subtle))
                })
                .child(number(at, cx))
                .children(said),
        );
    }
    line
}

pub(crate) fn flow(draw: &Draw, steps: &[Vec<Item>], window: &mut Window, cx: &mut App) -> Div {
    let t = theme::get(cx).clone();
    let pad = t.space.s4;
    let frame = card(cx).w_full().p(pad);
    if steps.iter().flatten().all(|item| item.caption.is_none()) {
        return frame.child(names(draw, steps, window, cx));
    }
    let room = draw.width - pad * 2.0 - theme::stroke::HAIRLINE * 2.0;
    let fit = (room / (theme::MENU_WIDTH * 0.9)).floor() as usize;
    let count = steps.len();
    let across = count.div_ceil(count.div_ceil(fit.clamp(1, count.max(1))).max(1)).max(1);
    let width = room / across as f32;

    let mut cells: Vec<Div> = Vec::with_capacity(count);
    for (at, items) in steps.iter().enumerate() {
        let said = says(draw, items, window, cx);
        let cell = div()
            .debug_selector(move || format!("step-{at}"))
            .flex()
            .flex_none()
            .w(width)
            .gap(t.space.s2);
        cells.push(if across == 1 {
            cell.items_start().child(number(at, cx)).child(said)
        } else {
            let on = at + 1 < count;
            let line = div().flex_1().h(theme::stroke::HAIRLINE).bg(t.color.border_strong);
            cell.flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .pr(t.space.s2)
                        .child(number(at, cx))
                        .when(on, |d| d.child(line)),
                )
                .child(said.pr(t.space.s5))
        });
    }
    let mut cells = cells.into_iter().peekable();
    let mut list = div().flex().flex_col().gap(t.space.s5);
    while cells.peek().is_some() {
        list = list.child(div().flex().children(cells.by_ref().take(across)));
    }
    frame.child(list)
}
