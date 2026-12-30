//! The title bar of today's window: product and project on the left, Windows
//! caption buttons on the right. The caption areas are Windows' own, so drag,
//! double-click maximise and the snap layouts behave as in any window.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    div, prelude::FluentBuilder as _, App, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, Styled as _, Window, WindowControlArea,
};

use crate::window_front;

/// `product` is the side shown: "Aurora Build" or "Aurora Chat".
pub fn window_title(product: &str, project: Option<&str>) -> String {
    match project {
        Some(name) => format!("{name} — {product}"),
        None => product.to_string(),
    }
}

pub fn titlebar(
    product: &'static str,
    project: Option<SharedString>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    let opacity = if window_front::is_in_front(window) {
        1.
    } else {
        theme::opacity::DIM
    };
    let maximize = if window.is_maximized() {
        IconName::WindowRestore
    } else {
        IconName::WindowMaximize
    };

    div()
        .flex()
        .flex_none()
        .items_center()
        .h(theme::TITLEBAR_HEIGHT)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(t.space.s1h)
                .pl(t.space.s3)
                .opacity(opacity)
                .text_role(Role::Name, cx)
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .flex_none()
                        .font_weight(t.roles.get(Role::Strong).weight)
                        .text_color(t.color.text_muted)
                        .child(product),
                )
                .when_some(project, |row, name| {
                    row.child(div().flex_none().text_color(t.color.text_subtle).child("·"))
                        .child(div().truncate().text_color(t.color.text_subtle).child(name))
                }),
        )
        .child(caption("minimize", IconName::WindowMinimize, WindowControlArea::Min, opacity, cx))
        .child(caption("maximize", maximize, WindowControlArea::Max, opacity, cx))
        .child(caption("close", IconName::WindowClose, WindowControlArea::Close, opacity, cx))
}

fn caption(
    id: &'static str,
    icon: IconName,
    area: WindowControlArea,
    opacity: f32,
    cx: &App,
) -> impl IntoElement {
    let color = theme::get(cx).color;
    let (hover_bg, hover_fg) = if area == WindowControlArea::Close {
        (color.danger, color.on_danger)
    } else {
        (color.hover, color.text)
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(theme::CAPTION_BUTTON_WIDTH)
        .h_full()
        .opacity(opacity)
        .text_color(color.text_muted)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg).opacity(1.))
        .window_control_area(area)
        // Windows acts on the button through the caption hit test; taking the
        // press keeps it from starting a window move.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(Icon::new(icon).size(theme::icon::SM))
}
