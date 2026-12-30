//! Small pieces the page and every account card share: the logo, the state
//! dot, quiet lines of text, and the card with its head.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::brand::{self, AvatarSize, Who};
use gpui_kit::*;

/// A form in a window that may only look: dimmed and out of the pointer's
/// reach, so nothing looks editable before it is tried. The page still scrolls.
pub fn switched_off(body: impl IntoElement) -> Div {
    div()
        .relative()
        .child(div().opacity(theme::opacity::DIM).child(body))
        .child(
            div()
                .debug_selector(|| "switched-off".into())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .block_mouse_except_scroll(),
        )
}

pub enum Dot {
    Ready,
    Warn,
    Off,
}

pub fn dot(state: Dot, cx: &App) -> Div {
    let t = theme::get(cx);
    let color = match state {
        Dot::Ready => t.color.added,
        Dot::Warn => t.color.warning,
        Dot::Off => t.color.text_subtle,
    };
    div()
        .flex_none()
        .size(t.space.s1h)
        .rounded(t.radius.pill)
        .bg(color)
}

/// A secondary line.
pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .text_role(Role::Help, cx)
        .text_color(t.color.text_subtle)
        .child(text.into())
}

/// The smallest line, for hints under a name.
pub fn hint(text: impl Into<SharedString>, color: Hsla, cx: &App) -> Div {
    div()
        .text_role(Role::Name, cx)
        .text_color(color)
        .child(text.into())
}

/// A provider card's head: avatar, name and line, then its actions.
pub fn card_head(
    id: &str,
    name: &str,
    subtitle: impl Into<SharedString>,
    badges: impl IntoIterator<Item = AnyElement>,
    actions: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .items_center()
        .gap(t.space.s3)
        .p(t.space.s4)
        .border_b(theme::stroke::HAIRLINE)
        .border_color(t.color.border)
        .child(brand::avatar(
            Who {
                id,
                name,
                ..Who::default()
            },
            AvatarSize::Regular,
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .text_role(Role::Strong, cx)
                                                .child(SharedString::from(name.to_string()))
                        .children(badges),
                )
                .child(muted(subtitle, cx)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s1)
                .children(actions),
        )
}

/// Opens a website in the default browser.
pub fn web_button(
    id: &'static str,
    label: &'static str,
    url: &'static str,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    ui::icon_button(id, ui::Name::External, label, t.control.md, cx)
        .on_click(move |_, window, cx| ui::open_link(url, window, cx))
        .into_any_element()
}
