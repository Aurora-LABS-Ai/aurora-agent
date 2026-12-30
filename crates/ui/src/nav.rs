//! A row of a page list: icon, name, and the chosen one filled.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icon, label::label as label_line, Name};

/// `ui::nav_item("look", Name::Palette, "Look", true, cx).on_click(..)`.
/// The whole row is the button; Tab reaches it, Enter and Space press it.
pub fn nav_item(
    id: impl Into<ElementId>,
    name: Name,
    label: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Button {
    let t = theme::get(cx);
    let color = t.color;
    let label: SharedString = label.into();
    Button::new(id)
        .selected(chosen)
        .accessibility_label(label.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space.s2h)
        .w_full()
        .h(t.control.lg.height)
        .px(t.space.s2h)
        .rounded(t.control.md.radius)
        .border(theme::stroke::HAIRLINE)
        .border_color(if chosen {
            color.selected_line
        } else {
            color.transparent
        })
        .text_role(Role::Name, cx)
        .text_color(if chosen { color.text } else { color.text_row })
        // Over the Kit's own, which is too tight for some faces.
        .line_height(relative(theme::LINE_CLIP))
        .cursor_pointer()
        .when(chosen, |b| b.bg(color.selected).text_role(Role::Strong, cx))
        .when(!chosen, |b| {
            b.hover(move |s| s.bg(color.hover).text_color(color.text))
        })
        .active(move |s| s.bg(color.press))
        .focus_visible(move |s| s.border_color(color.focus))
        .child(icon(name).size(theme::icon::LG))
        .child(label_line(label).flex_1())
}
