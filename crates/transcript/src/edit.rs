//! Changing a sent message: the bubble becomes a text box. Sending it cuts the
//! chat back to that message, so nothing is offered while a turn runs, and the
//! box says what will be replaced.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use crate::view::TranscriptView;

/// The message being changed.
pub(crate) struct Editing {
    pub id: String,
    pub words: Entity<ui::TextareaState>,
    /// Enter sends; Shift+Enter makes a line.
    _enter: Subscription,
}

const MAX_ROWS: usize = 10;

impl Editing {
    pub fn new(
        id: String,
        text: &str,
        window: &mut Window,
        cx: &mut Context<TranscriptView>,
    ) -> Self {
        let words = cx.new(|cx| {
            ui::TextareaState::new(window, cx)
                .auto_grow(1, MAX_ROWS)
                .submit_on_enter(true)
        });
        words.update(cx, |words, cx| {
            words.set_value(text.to_string(), window, cx);
            let end = words.value().len();
            words.set_selected_range(end..end, cx);
            words.focus(window, cx);
        });
        let _enter = cx.subscribe(&words, |view, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::PressEnter { shift: false, .. }) {
                view.send_edit(cx);
            }
        });
        Self { id, words, _enter }
    }

    /// The box in the bubble's place.
    pub fn view(&self, cx: &mut Context<TranscriptView>) -> AnyElement {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let cancel = ui::button("edit-cancel", "Cancel", ui::ButtonKind::Secondary, cx)
            .on_click(cx.listener(|view, _, _, cx| view.stop_editing(cx)));
        let send = ui::button("edit-send", "Send", ui::ButtonKind::Primary, cx)
            .on_click(cx.listener(|view, _, _, cx| view.send_edit(cx)));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space.s2)
            .debug_selector(|| "editing".into())
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    view.stop_editing(cx);
                }
            }))
            .child(ui::text_area(&self.words).full())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_role(Role::Help, cx)
                            .text_color(color.text_subtle)
                            .child("Everything after this message is replaced."),
                    )
                    .child(div().debug_selector(|| "edit-cancel".into()).child(cancel))
                    .child(div().debug_selector(|| "edit-send".into()).child(send)),
            )
            .into_any_element()
    }
}
