//! The round button that sends, and a text box with that button inside it.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use theme::{icon, opacity, stroke as line};

/// Empty: a quiet disc. With words: a solid disc in the text colour with the
/// arrow cut out in the box's own colour. Never the accent.
pub fn send_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    size: Pixels,
    cx: &App,
) -> Stateful<Div> {
    let color = theme::get(cx).color;
    let (fill, mark) = if enabled {
        (color.text, color.composer)
    } else {
        (color.selected, color.text_subtle)
    };
    round_button(id, label, size, cx)
        .bg(fill)
        .when(enabled, |this| {
            // Pressed, it gives way at once.
            this.cursor_pointer()
                .hover(|s| s.opacity(opacity::SOFT))
                .active(|s| s.opacity(opacity::LABEL))
        })
        .when(!enabled, |this| this.cursor_not_allowed())
        .child(arrow(mark))
}

/// The disc itself, for what stands in the send button's place.
pub fn round_button(id: &'static str, label: &'static str, size: Pixels, cx: &App) -> Stateful<Div> {
    let t = theme::get(cx);
    div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size)
        .rounded(t.radius.pill)
        .tab_index(0)
        .focus_visible(|s| s.opacity(opacity::SOFT))
        .tooltip(crate::tooltip(label))
}

/// The window's own send glyph (`AgentIcon.tsx`, "send"), on a 24 unit box.
fn arrow(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let unit = f32::from(bounds.size.width) / 24.;
            let at = |x: f32, y: f32| bounds.origin + point(px(x * unit), px(y * unit));
            let mut path = PathBuilder::stroke(px(line::GLYPH * unit));
            path.style = PathStyle::Stroke(StrokeOptions {
                line_width: line::GLYPH * unit,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                miter_limit: 4.,
            });
            path.move_to(at(12., 19.));
            path.line_to(at(12., 5.));
            path.move_to(at(5.5, 11.5));
            path.line_to(at(12., 5.));
            path.line_to(at(18.5, 11.5));
            match path.build() {
                Ok(path) => window.paint_path(path, color),
                Err(error) => eprintln!("could not draw the send arrow: {error}"),
            }
        },
    )
    .size(icon::LG)
}

/// A text box as wide as what holds it, with `go` inside it at the right, level
/// with the last line. The look of [`crate::text_area`].
pub fn send_box(
    words: &Entity<TextareaState>,
    disabled: bool,
    go: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    div()
        .w_full()
        .flex()
        .items_end()
        .gap(t.space.s1)
        .px(t.space.s1)
        .rounded(t.control.md.radius)
        .border(line::HAIRLINE)
        .border_color(t.color.input_line)
        .bg(t.color.field)
        .text_role(Role::Name, cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Textarea::new(words).appearance(false).disabled(disabled)),
        )
        // The text has its own room above and below; this gives the button the same.
        .child(div().flex_none().py(t.space.s1).child(go))
}
