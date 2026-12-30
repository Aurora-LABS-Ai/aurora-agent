//! The user's own line about a provider, edited in place
//! (`ProviderDescription.tsx`): Enter saves, Escape puts back what was there,
//! leaving the field saves.

use aurora_models::description;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::ConnectionTab;
use crate::parts;

const MAX: usize = 150;

impl ConnectionTab {
    fn begin_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stored = self
            .provider(cx)
            .and_then(|p| p.description)
            .unwrap_or_default();
        let input = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("What this provider is for")
                .default_value(stored)
        });
        self.about_events =
            Some(
                cx.subscribe(&input, |tab, _, event: &ui::InputEvent, cx| match event {
                    ui::InputEvent::PressEnter { .. } | ui::InputEvent::Blur => {
                        tab.commit_about(cx)
                    }
                    ui::InputEvent::Change => cx.notify(),
                    _ => {}
                }),
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        self.about = Some(input);
        cx.notify();
    }

    fn commit_about(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.about.take() else {
            return;
        };
        let next = description(&input.read(cx).value());
        self.edit(move |p| p.description = next.clone(), cx);
        cx.notify();
    }

    fn cancel_about(&mut self, cx: &mut Context<Self>) {
        self.about = None;
        cx.notify();
    }

    pub(super) fn about_view(&self, stored: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (space, color, small) = (t.space, t.color, t.control.sm);
        if let Some(input) = &self.about {
            let used = input.read(cx).value().chars().count();
            let count = if used > MAX {
                color.danger
            } else {
                color.text_subtle
            };
            return div()
                .flex()
                .items_center()
                .gap(space.s2)
                .capture_key_down(cx.listener(|tab, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        tab.cancel_about(cx);
                    }
                }))
                // A click elsewhere does not take the cursor out of a field.
                .on_mouse_down_out(cx.listener(|tab, _, _, cx| tab.commit_about(cx)))
                .child(
                    div()
                        .min_w_0()
                        .child(ui::field(input).width(theme::COLUMN_WIDTH)),
                )
                .child(parts::hint(format!("{used}/{MAX}"), count, cx))
                .into_any_element();
        }
        let tip = if stored.is_some() {
            "Edit description"
        } else {
            "Add a description"
        };
        let pencil = ui::icon_button("about-edit", ui::Name::Pencil, tip, small, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.begin_about(window, cx)));
        let mut line = div().flex().items_center().gap(space.s1h);
        if let Some(text) = stored {
            line = line.child(parts::muted(text, cx).truncate());
        }
        line.child(pencil).into_any_element()
    }
}
