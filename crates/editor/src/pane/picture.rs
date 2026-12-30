//! A picture: fitted to the tab, or at its own size after a click.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{size_words, Pane};

pub(super) fn view(
    image: std::sync::Arc<Image>,
    size: Option<(u32, u32)>,
    bytes: u64,
    actual: bool,
    cx: &mut Context<Pane>,
) -> AnyElement {
    let t = theme::get(cx);
    let mut words = match size {
        Some((w, h)) => format!("{w} × {h}, {}", size_words(bytes)),
        None => size_words(bytes),
    };
    if size.is_some() {
        words = format!(
            "{words}. Click the picture to {}.",
            if actual { "fit it" } else { "see it at actual size" }
        );
    }
    let picture = match size.filter(|_| actual) {
        Some((w, h)) => img(image).w(px(w as f32)).h(px(h as f32)).flex_none(),
        None => img(image)
            .size_full()
            .object_fit(ObjectFit::ScaleDown),
    };
    let frame = div()
        .id("picture")
        .debug_selector(|| "picture".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .when(actual, |d| d.overflow_scroll())
        .when(!actual, |d| d.items_center().justify_center())
        .cursor_pointer()
        .child(picture)
        .on_click(cx.listener(|pane, _, _, cx| {
            pane.actual_size = !pane.actual_size;
            cx.notify();
        }));
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(t.space.s2)
        .p(t.space.s4)
        .child(frame)
        .child(
            div()
                .flex_none()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_muted)
                .child(words),
        )
        .into_any_element()
}
