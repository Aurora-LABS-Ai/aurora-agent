//! The pieces of an account card, shared by every provider that has one.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::view::{level, Level, Meter, Tile};
use crate::parts;

/// One window: what it is, how much of it is gone, and the bar.
pub fn meter(meter: &Meter, cx: &App) -> Div {
    let t = theme::get(cx);
    let head = div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap(t.space.s3)
        .child(
            div()
                .text_role(Role::Strong, cx)
                                .child(meter.label.clone()),
        )
        .child(parts::muted(meter.meta.clone(), cx));
    let mut out = div().flex().flex_col().gap(t.space.s1h).child(head);
    if let Some(used) = meter.used {
        let fill = match level(used) {
            Level::Ordinary => t.color.accent,
            Level::High => t.color.warning,
            Level::Full => t.color.danger,
        };
        out = out.child(
            div()
                .w_full()
                .h(t.space.s1h)
                .rounded(t.radius.pill)
                .bg(t.color.field)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded(t.radius.pill)
                        .bg(fill)
                        .w(relative(used.clamp(0.0, 1.0))),
                ),
        );
    }
    out
}

/// A label, the figure, and what it is made of; side by side and equal.
pub fn tiles(tiles: &[Tile], cx: &App) -> Div {
    let t = theme::get(cx);
    let mut row = div().flex().flex_wrap().gap(t.space.s6);
    for tile in tiles {
        row = row.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(theme::MENU_WIDTH * 0.7)
                .gap(t.space.half)
                .child(parts::hint(tile.label.clone(), t.color.text_muted, cx))
                .child(
                    div()
                        .text_role(Role::Group, cx)
                                                .child(tile.value.clone()),
                )
                .child(parts::muted(tile.sub.clone(), cx)),
        );
    }
    row
}

/// The reason a read failed, and one way to try again.
pub fn failed(
    reason: &str,
    retry: ui::ButtonKind,
    cx: &App,
) -> (Div, gpui_kit::component::button::Button) {
    let t = theme::get(cx);
    let words = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(t.space.s2)
        .child(ui::inline_error(reason.to_string(), cx));
    (words, ui::button("account-retry", "Try again", retry, cx))
}
