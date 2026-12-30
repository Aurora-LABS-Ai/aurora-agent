//! The confirmation a destructive action asks first, and toasts.
//!
//! Both need the window opened with `gpui_kit::open_window`, which draws
//! dialogs and toasts over the view.

use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

use crate::{button, ButtonKind, Tone};

/// What the dialog says.
#[derive(Clone, Debug)]
pub struct Confirm {
    pub title: SharedString,
    pub message: SharedString,
    /// The word on the action button, e.g. "Delete".
    pub action: SharedString,
    /// Solid red action button.
    pub destructive: bool,
}

/// Ask before doing it. Cancel is first and has the focus, so Enter and Escape
/// both leave things as they are.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    ask: Confirm,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let on_confirm = Rc::new(on_confirm);
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = theme::get(cx);
        let on_confirm = on_confirm.clone();
        let kind = if ask.destructive {
            ButtonKind::Destructive
        } else {
            ButtonKind::Primary
        };
        dialog
            .title(ask.title.clone())
            .close_button(false)
            .centered()
            .child(
                div()
                    .text_role(Role::Help, cx)
                    .text_color(t.color.text_muted)
                    .child(ask.message.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        button("confirm-cancel", "Cancel", ButtonKind::Secondary, cx)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        button("confirm-action", ask.action.clone(), kind, cx).on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                on_confirm(window, cx);
                            },
                        ),
                    ),
            )
    });
}

/// A short message that leaves by itself. For things with no control to change:
/// a failed save, a copied link.
pub fn toast(window: &mut Window, cx: &mut App, tone: Tone, message: impl Into<SharedString>) {
    let note = match tone {
        Tone::Neutral => Notification::info(message),
        Tone::Success => Notification::success(message),
        Tone::Warning => Notification::warning(message),
        Tone::Danger => Notification::error(message),
    };
    window.push_notification(note, cx);
}
