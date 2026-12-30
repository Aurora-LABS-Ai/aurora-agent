//! One quiet line across the top of a page that says something about the whole
//! page ("changes are switched off"). Put it above the part that scrolls, so it
//! stays in view.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::*;

use crate::{icon, Name};

/// `column.child(ui::band(words, cx)).child(scrolling_page)`
///
/// At the very top of a rounded sheet, round its top corners too: a sheet does
/// not clip them.
pub fn band(words: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let t = theme::get(cx);
    let words: SharedString = words.into();
    div()
        .id("page-band")
        .debug_selector(|| "page-band".into())
        .flex()
        .flex_none()
        .w_full()
        .items_center()
        .gap(t.space.s2)
        .px(t.space.s4)
        .py(t.space.s1h)
        .border_b(theme::stroke::HAIRLINE)
        .border_color(t.color.border)
        .bg(t.color.quiet)
        .text_role(Role::Help, cx)
        .text_color(t.color.text_muted)
        // The whole sentence, where the window is too narrow for one line.
        .tooltip(crate::tooltip(words.clone()))
        .child(
            icon(Name::Alert)
                .size(theme::icon::MD)
                .flex_none()
                .text_color(t.color.text_subtle),
        )
        .child(crate::label(words).flex_1())
}
