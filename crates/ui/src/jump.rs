//! "Jump to latest": a small raised disc with the arrow of today's button.

use aurora_theme as theme;
use gpui_kit::*;

use crate::{icon, tooltip, Name};

/// The disc only; it floats over the bottom edge of what it jumps in.
pub fn jump_to_end(
    id: impl Into<ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    let color = t.color;
    let label = "Jump to latest";

    div()
        .id(id)
        .size(t.control.md.height)
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius.pill)
        .bg(color.popover)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.border_strong)
        .shadow(t.shadow.float.clone())
        .text_color(color.text_muted)
        .cursor_pointer()
        // It floats over rows that are controls too: without this one click
        // jumped and also opened the step under the button.
        .block_mouse_except_scroll()
        .hover(|this| this.bg(color.popover_hover).text_color(color.text))
        // The disc floats, so its press is laid over its own fill.
        .active(|this| this.bg(color.popover_hover.blend(color.press)))
        .role(Role::Button)
        .aria_label(label)
        .tooltip(tooltip(label))
        .child(icon(Name::JumpArrow).size(theme::icon::XL))
        .on_click(on_click)
}
