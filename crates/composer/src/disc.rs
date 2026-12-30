//! The round button at the right of the row: send, or stop while a reply runs.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::{
    div, App, InteractiveElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _,
};

use theme::{icon, opacity};

pub fn send(enabled: bool, cx: &App) -> Stateful<gpui_kit::Div> {
    send_button("composer-send", "Send message", enabled, cx)
}

/// The same disc for another box that sends (the Images page), under its own
/// id and label.
pub fn send_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    cx: &App,
) -> Stateful<gpui_kit::Div> {
    ui::send_button(id, label, enabled, theme::get(cx).control.lg.height, cx)
}

/// The dot matrix says a reply is running; under the pointer it gives way to a
/// red square. The whole disc is the button.
pub fn stop(cx: &App) -> Stateful<gpui_kit::Div> {
    let t = theme::get(cx);
    let (accent, danger, still) = (t.color.accent, t.color.removed, t.reduce_motion);
    let (dot, gap, corner) = (t.space.s1, t.space.half, t.radius.xxs);
    let dot_corner = t.radius.pill;
    ui::round_button("composer-stop", "Stop generating", t.control.lg.height, cx)
        .group("composer-stop")
        .cursor_pointer()
        .active(|s| s.opacity(opacity::LABEL))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .group_hover("composer-stop", |s| s.opacity(0.))
                .child(ui::dots("composer-matrix", accent, still, dot, gap, dot_corner)),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.)
                .group_hover("composer-stop", |s| s.opacity(1.))
                .child(div().size(icon::SM).rounded(corner).bg(danger)),
        )
}
