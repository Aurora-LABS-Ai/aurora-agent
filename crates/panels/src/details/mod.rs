//! Conversation details and project details: the engine counts, this draws.
pub(crate) mod format;
mod project;
mod session;

pub use project::Project;
pub use session::Session;

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

fn heading(words: impl Into<SharedString>, note: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme::get(cx);
    let note: SharedString = note.into();
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(t.space.s2)
        .pt(t.space.s2)
        .child(div().text_role(Role::Strong, cx).child(words.into()))
        .child(
            div()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_subtle)
                .child(note),
        )
}

/// A name on the left, its figure on the right.
fn pair(
    name: impl Into<SharedString>,
    value: impl Into<SharedString>,
    colour: Option<Hsla>,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_none()
        .gap(t.space.s2)
        .text_role(Role::Name, cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(t.color.text_muted)
                .child(name.into()),
        )
        .child(
            div()
                .flex_none()
                .text_color(colour.unwrap_or(t.color.text))
                .child(value.into()),
        )
}

/// The page every details view sits in.
fn page(id: &'static str, scroll: &ScrollHandle, cx: &App) -> Stateful<Div> {
    let t = theme::get(cx);
    div()
        .id(id)
        .size_full()
        .flex()
        .flex_col()
        .gap(t.space.s2)
        .overflow_y_scroll()
        .track_scroll(scroll)
        // Today's `.agw-sess`: the same room on both sides.
        .px(t.space.s4)
        .py(t.space.s2)
        .text_role(Role::Name, cx)
        .text_color(t.color.text)
}

fn note(words: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .p(t.space.s3)
        .text_color(t.color.text_muted)
        .child(words.into())
}

/// Something could not be read: why, and a way to ask again.
fn failed(
    error: String,
    retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(t.space.s2)
        .p(t.space.s3)
        .text_role(Role::Name, cx)
        .child(ui::inline_error(error, cx))
        .child(div().debug_selector(|| "try-again".into()).child(
            ui::button("try-again", "Try again", ui::ButtonKind::Secondary, cx).on_click(retry),
        ))
}
