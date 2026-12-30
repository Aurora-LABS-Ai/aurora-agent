//! `ui::nav_item` with a file's own coloured icon in the place of a symbol: the
//! Files tree's names and the editor tabs.

use aurora_theme::{self as theme, Role, TextRole};
use aurora_ui as ui;
use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(crate) fn file_button(
    id: impl Into<ElementId>,
    icon: ui::FileIcon,
    name: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Button {
    let t = theme::get(cx);
    let color = t.color;
    let name: SharedString = name.into();
    Button::new(id)
        .selected(chosen)
        .accessibility_label(name.clone())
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
        .line_height(relative(theme::LINE_CLIP))
        .cursor_pointer()
        .when(chosen, |b| b.bg(color.selected).text_role(Role::Strong, cx))
        .when(!chosen, |b| {
            b.hover(move |s| s.bg(color.hover).text_color(color.text))
        })
        .active(move |s| s.bg(color.press))
        .focus_visible(move |s| s.border_color(color.focus))
        .child(icon.size(theme::icon::LG))
        .child(div().flex_1().min_w_0().truncate().child(name))
}
