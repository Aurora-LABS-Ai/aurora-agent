//! Small read-only parts: a badge, a progress bar, an empty state, an error
//! written where it happened.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::Progress;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icon, Name};

/// How something ended. Neutral is a plain grey tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Success,
    Warning,
    Danger,
}

impl Tone {
    fn paint(self, c: theme::Colors) -> (Hsla, Hsla) {
        match self {
            Tone::Neutral => (c.text_muted, c.quiet),
            Tone::Success => (c.added, c.added_soft),
            Tone::Warning => (c.warning, c.warning_soft),
            Tone::Danger => (c.removed, c.removed_soft),
        }
    }
}

/// A status tag: coloured words on a faint tint of the same colour.
pub fn badge(text: impl Into<SharedString>, tone: Tone, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    let (fg, bg) = tone.paint(t.color);
    div()
        .flex_none()
        .px(t.space.s1h)
        .py(t.space.half / 2.0)
        .rounded(t.radius.sm)
        .bg(bg)
        .text_color(fg)
        .text_role(Role::Quiet, cx)
        .whitespace_nowrap()
        .child(text.into())
}

/// A bar from 0 to 1, filling the width it is given.
pub fn progress(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    done: f32,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    let done = if done.is_finite() {
        done.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Progress::new(id)
        .value(done * 100.0)
        .accessibility_label(label)
        .w_full()
        .h(t.space.s1)
        .rounded(t.radius.pill)
        .overflow_hidden()
        .bg(t.color.border_strong)
        .child(div().h_full().w(relative(done)).bg(t.color.accent))
}

/// Why there is nothing here, and one way forward.
pub fn empty_state(
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    action: Option<AnyElement>,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(t.space.s2)
        .py(t.space.s6)
        .px(t.space.s4)
        .text_center()
        .child(
            div()
                .text_role(Role::Strong, cx)
                .text_color(t.color.text)
                .child(title.into()),
        )
        .child(
            div()
                .text_role(Role::Help, cx)
                .text_color(t.color.text_subtle)
                .child(hint.into()),
        )
        .when_some(action, |d, action| d.child(action))
}

/// A failure with its real reason, under the thing that failed.
pub fn inline_error(message: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    let message: SharedString = message.into();
    div()
        .id(message.clone())
        .role(gpui_kit::Role::Alert)
        .flex()
        .items_start()
        .gap(t.space.s1h)
        .text_role(Role::Help, cx)
        .text_color(t.color.removed)
        .child(
            div()
                .flex_none()
                .pt(t.space.half)
                .child(icon(Name::Alert).size(theme::icon::MD)),
        )
        .child(div().min_w_0().child(message))
}
