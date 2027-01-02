//! Buttons: the Kit's (focus, keyboard, disabled, loading) in the theme's sizes
//! and in today's colours.
//!
//! `button(id, "Save", ButtonKind::Primary, cx).on_click(..)`. Busy is
//! `.loading(true)` (a spinner, further clicks ignored), disabled is
//! `.disabled(true)`.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::*;

use crate::{chevron, icon, Name};

/// Every button in the program has one of these looks. The list is closed: a new
/// one needs Alvan's yes (`theme/tests/literals.rs` holds it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one main action of an area, filled with the accent.
    Primary,
    /// The ordinary button, on a quiet fill.
    #[default]
    Secondary,
    /// No fill until the pointer is on it.
    Ghost,
    /// Red words on the ordinary fill: a quiet "Remove" in a list.
    Danger,
    /// Solid red: the final "Delete" in a confirmation.
    Destructive,
    /// Green words on the ordinary fill.
    Success,
}

/// Words, hover and press of a colour the Kit has no variant for in our look.
/// The resting fill is set on the button itself.
fn custom(words: Hsla, hover: Hsla, press: Hsla, cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .foreground(words)
        .hover(hover)
        .active(press)
}

/// A button with words, at the ordinary control height.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: ButtonKind,
    cx: &App,
) -> Button {
    let t = theme::get(cx);
    let c = t.color;
    let size = t.control.md;
    let label: SharedString = label.into();
    let base = Button::new(id);
    // The Kit's own variants where the theme gives them today's colours, so a
    // disabled button fades as the Kit does it.
    let button = match look {
        ButtonKind::Primary => base.primary().label(label),
        ButtonKind::Secondary => base.secondary().label(label),
        ButtonKind::Ghost => base
            .custom(custom(c.text_muted, c.hover, c.press, cx).hover_foreground(c.text))
            .label(label),
        ButtonKind::Danger => base
            .custom(custom(c.removed, c.removed_soft, c.removed_line, cx))
            .bg(c.field)
            .label(label),
        ButtonKind::Success => base
            .custom(custom(c.added, c.added_soft, c.added_line, cx))
            .bg(c.field)
            .label(label),
        ButtonKind::Destructive => base
            .custom(custom(c.on_danger, c.danger_press, c.danger_press, cx))
            .bg(c.danger)
            .label(label),
    };
    let button = button
        .h(size.height)
        .px(size.pad)
        .rounded(size.radius)
        .text_role(Role::Strong, cx)
        // Over the Kit's own, which is too tight for some faces.
        .line_height(relative(theme::LINE_CLIP));
    if look == ButtonKind::Ghost {
        button
    } else {
        button.shadow(t.shadow.control.clone())
    }
}

/// A square button holding one icon. `label` is its tooltip and accessible
/// name, so an icon is never unexplained.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: Name,
    label: impl Into<SharedString>,
    size: theme::ControlSize,
    cx: &App,
) -> Button {
    icon_button_of(id, icon(name), label, size, cx)
}

/// An icon button around an icon the caller has changed (turned, tinted).
pub fn icon_button_of(
    id: impl Into<ElementId>,
    mark: gpui_kit::component::Icon,
    label: impl Into<SharedString>,
    size: theme::ControlSize,
    cx: &App,
) -> Button {
    square(id, mark.size(size.icon), label, size, cx)
}

/// An icon button whose icon is the arrow of something that opens: it turns as
/// it opens. The arrow is kept under `id`, so give each row its own.
pub fn chevron_button(
    id: impl Into<ElementId>,
    open: bool,
    label: impl Into<SharedString>,
    size: theme::ControlSize,
    cx: &App,
) -> Button {
    let id = id.into();
    let arrow = chevron(id.clone(), open).size(size.icon);
    square(id, arrow, label, size, cx)
}

/// A quiet button that opens what its words name, the turning arrow first.
pub fn disclosure_button(
    id: impl Into<ElementId>,
    open: bool,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let id = id.into();
    let label: SharedString = label.into();
    // The Kit writes its label before any child: so the words are a child too,
    // and the gap the empty label leaves is taken back.
    button(id.clone(), "", ButtonKind::Ghost, cx)
        .accessibility_label(label.clone())
        .child(chevron(id, open).size(theme::icon::MD))
        .child(label)
        .pl(theme::get(cx).space.s1)
}

/// The square button around one thing drawn.
fn square(
    id: impl Into<ElementId>,
    mark: impl IntoElement,
    label: impl Into<SharedString>,
    size: theme::ControlSize,
    cx: &App,
) -> Button {
    let c = theme::get(cx).color;
    let label: SharedString = label.into();
    // Not the Kit's ghost with a colour of ours on top: that would keep the
    // icon bright when the button is disabled.
    let button = Button::new(id)
        .custom(custom(c.text_muted, c.hover, c.press, cx).hover_foreground(c.text))
        .size(size.height)
        .p(px(0.0))
        .rounded(size.radius)
        .child(mark);
    if label.is_empty() {
        button
    } else {
        // A name can hold a whole command ("Dismiss …").
        button.tooltip(crate::tooltip_lines(&label))
    }
}
