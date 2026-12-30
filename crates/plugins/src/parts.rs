//! Small layout pieces only this page draws.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use aurora_ui as ui;
use gpui_kit::base::Button;
use gpui_kit::component::input::Escape;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A line of quiet words.
pub(crate) fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .text_role(Role::Help, cx)
        .text_color(t.color.text_subtle)
        .child(text.into())
}

/// Text kept as written, in the code font, that scrolls when it is long.
pub(crate) fn code(id: &'static str, text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    div()
        .id(id)
        .w_full()
        .max_h(theme::MENU_WIDTH)
        .px(t.space.s3)
        .py(t.space.s2)
        .rounded(t.radius.sm)
        .bg(t.color.code_surface)
        .text_role(Role::Code, cx)
        .text_color(t.color.text_muted)
        .child(text.into())
        .overflow_y_scrollbar()
        .id(id)
}

/// Controls side by side, wrapping in a narrow window.
pub(crate) fn controls(cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.space.s2)
}

/// A label over a field.
pub(crate) fn labelled(label: &'static str, control: impl IntoElement, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .w_full()
        .child(
            div()
                .text_role(Role::Strong, cx)
                .child(label),
        )
        .child(control)
}

/// A search box that Escape empties.
pub(crate) fn search_box(state: &Entity<ui::InputState>) -> Div {
    let held = state.clone();
    div()
        .capture_action(move |_: &Escape, window, cx| {
            if !held.read(cx).value().is_empty() {
                cx.stop_propagation();
                held.update(cx, |state, cx| state.set_value("", window, cx));
            }
        })
        .child(ui::search(state).full())
}

/// One line of the left list.
pub(crate) struct Pick {
    pub id: ElementId,
    pub chosen: bool,
    pub name: SharedString,
    /// A second line, cut where it ends.
    pub under: Option<SharedString>,
    /// The state's colour, as a dot before the name.
    pub dot: Option<Hsla>,
    /// A few words before the control.
    pub side: Option<(SharedString, Hsla)>,
    /// Not in use: its name steps back.
    pub quiet: bool,
    pub control: Option<AnyElement>,
}

impl Pick {
    /// The row; the caller says what a press does. Tab reaches it, Enter and
    /// Space press it.
    pub fn row(self, cx: &App) -> Button {
        let t = theme::get(cx);
        let color = t.color;
        let held = (self.id.clone(), "control");
        Button::new(self.id)
            .selected(self.chosen)
            .accessibility_label(self.name.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2h)
            .w_full()
            .min_h(t.control.lg.height)
            .px(t.space.s2h)
            .py(t.space.s1)
            .rounded(t.control.md.radius)
            .border(theme::stroke::HAIRLINE)
            .border_color(if self.chosen { color.selected_line } else { color.transparent })
            .cursor_pointer()
            .focus_visible(move |s| s.border_color(color.focus))
            .when(self.chosen, |d| d.bg(color.selected))
            .when(!self.chosen, |d| d.hover(move |s| s.bg(color.hover)))
            .active(move |s| s.bg(color.press))
            .children(self.dot.map(|dot| {
                div().flex_none().size(t.space.s1h).rounded(t.radius.pill).bg(dot)
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Name, cx)
                            .text_color(if self.quiet && !self.chosen { color.text_muted } else { color.text })
                            .child(self.name),
                    )
                    .children(self.under.map(|under| {
                        div()
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(color.text_subtle)
                            .child(under)
                    })),
            )
            .children(self.side.map(|(words, ink)| {
                div().flex_none().text_role(Role::Quiet, cx).text_color(ink).child(words)
            }))
            // A press on the switch is not a press on the row.
            .children(self.control.map(|control| {
                ui::own_press(div().id(ElementId::NamedChild(std::sync::Arc::new(held.0), held.1.into())))
                    .flex_none()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(control)
            }))
    }
}

/// A named group of the left list.
pub(crate) fn group(name: &'static str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap(t.space.half)
        .child(
            div()
                .px(t.space.s2h)
                .pb(t.space.s1)
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(name),
        )
        .children(rows)
        .into_any_element()
}
