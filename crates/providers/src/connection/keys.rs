//! Backup keys (`ApiKeyPoolEditor`): a key that is busy or fails hands over to
//! the next one. Removing one that holds a key asks first.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::ConnectionTab;
use crate::parts;

pub struct Row {
    /// Stays with its row when others are removed.
    pub id: usize,
    pub input: Entity<ui::InputState>,
    _events: Subscription,
}

impl ConnectionTab {
    pub(super) fn key_row(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Row {
        self.next_key += 1;
        let masked = !self.reveal;
        let input = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("sk-…")
                .masked(masked)
                .default_value(value)
        });
        let events = cx.subscribe(&input, |tab, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                tab.save_keys(cx);
            }
        });
        Row {
            id: self.next_key,
            input,
            _events: events,
        }
    }

    /// Empty rows stay on screen and are not saved.
    fn save_keys(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .keys
            .iter()
            .map(|row| row.input.read(cx).value().to_string())
            .filter(|k| !k.trim().is_empty())
            .collect();
        let keys = Some(keys).filter(|k| !k.is_empty());
        self.edit(move |p| p.api_keys = keys.clone(), cx);
    }

    fn drop_key(&mut self, id: usize, cx: &mut Context<Self>) {
        self.keys.retain(|row| row.id != id);
        self.save_keys(cx);
        cx.notify();
    }

    fn ask_remove_key(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let holds_a_key = self
            .keys
            .iter()
            .any(|row| row.id == id && !row.input.read(cx).value().trim().is_empty());
        if !holds_a_key {
            self.drop_key(id, cx);
            return;
        }
        let this = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: "Remove this backup key?".into(),
                message: "Aurora cannot show it again. Copy it first if you need it.".into(),
                action: "Remove key".into(),
                destructive: true,
            },
            move |_, cx| {
                // Ignored: the page was closed.
                let _ = this.update(cx, |tab, cx| tab.drop_key(id, cx));
            },
        );
    }

    fn toggle_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal = !self.reveal;
        let masked = !self.reveal;
        for row in &self.keys {
            row.input
                .update(cx, |input, cx| input.set_masked(masked, window, cx));
        }
        cx.notify();
    }

    pub(super) fn backup_view(&self, pool: usize, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (space, muted, small) = (t.space, t.color.text_muted, t.control.sm);
        let mut head =
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(parts::hint("Backup keys", muted, cx));
        if pool > 1 {
            head = head.child(ui::badge(format!("{pool} keys"), ui::Tone::Success, cx));
        }
        let mut out = div().flex().flex_col().gap(space.s2).child(head);
        for row in &self.keys {
            let id = row.id;
            out =
                out.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s1h)
                        .max_w(theme::COLUMN_WIDTH + small.height + space.s1h)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(ui::password(&row.input).width(theme::COLUMN_WIDTH)),
                        )
                        .child(
                            ui::icon_button(
                                SharedString::from(format!("key-remove-{id}")),
                                ui::Name::Close,
                                "Remove key",
                                small,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |tab, _, window, cx| tab.ask_remove_key(id, window, cx),
                            )),
                        ),
                );
        }
        let mut actions = div().flex().items_center().gap(space.s2).child(
            ui::button("key-add", "Add key", ui::ButtonKind::Secondary, cx).on_click(cx.listener(
                |tab, _, window, cx| {
                    let row = tab.key_row(String::new(), window, cx);
                    tab.keys.push(row);
                    cx.notify();
                },
            )),
        );
        if !self.keys.is_empty() {
            let (icon, tip) = if self.reveal {
                (ui::Name::EyeOff, "Hide keys")
            } else {
                (ui::Name::Eye, "Show keys")
            };
            actions = actions.child(
                ui::icon_button("key-reveal", icon, tip, small, cx)
                    .on_click(cx.listener(|tab, _, window, cx| tab.toggle_reveal(window, cx))),
            );
        }
        out.child(actions).child(parts::muted(
            "Optional. If one key is busy or fails, the next one is used.",
            cx,
        ))
    }
}
