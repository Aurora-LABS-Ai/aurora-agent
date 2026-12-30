//! The chip in the header when a turn ends (`JustFinishedFlash` in
//! `ConversationPane.tsx`): a check, the chat's name, "finished". It goes by
//! itself after a few seconds; a click opens that chat. For the chat on screen
//! the name already stands beside it, so only "Finished" is said.

use aurora_chat_surface::Surface;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::{
    div, prelude::FluentBuilder as _, Animation, AnimationExt as _, AnyElement, Context,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task,
};

use crate::shell::Shell;

pub struct Ended {
    pub chat: String,
    title: SharedString,
    failed: bool,
    /// Tells one ending from the next, so each fades in.
    number: usize,
    _away: Task<()>,
}

impl Shell {
    pub fn note_ended(&mut self, chat: &str, failed: bool, cx: &mut Context<Self>) {
        if !self.saved.header_flash {
            return;
        }
        let title = self
            .rail
            .find(chat)
            .map(|(_, chat)| chat.title.clone())
            .unwrap_or_else(|| "Chat".into());
        let away = cx.background_executor().timer(theme::motion::ENDED);
        self.ended_count += 1;
        self.ended = Some(Ended {
            chat: chat.to_string(),
            title: title.into(),
            failed,
            number: self.ended_count,
            // Replaced by the next ending, which starts its own time.
            _away: cx.spawn(async move |this, cx| {
                away.await;
                // Fails only once the window is gone.
                let _ = this.update(cx, |this, cx| {
                    this.ended = None;
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }

    /// Open the chat that ended, on whichever side it lives.
    fn open_ended(&mut self, cx: &mut Context<Self>) {
        let Some(ended) = self.ended.take() else {
            return;
        };
        cx.notify();
        if self.selected.as_ref() == Some(&ended.chat) {
            return;
        }
        let side = if self.rail.is_aurora(&ended.chat) {
            Surface::Chat
        } else {
            Surface::Build
        };
        self.switch_surface(side, cx);
        self.open_chat(&ended.chat, cx);
    }

    pub fn ended_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ended = self.ended.as_ref()?;
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let here = self.selected.as_ref() == Some(&ended.chat);
        let (mark, ink, word) = match (ended.failed, here) {
            (false, true) => (ui::Name::Check, color.added, "Finished"),
            (false, false) => (ui::Name::Check, color.added, "finished"),
            (true, true) => (ui::Name::Alert, color.danger, "Failed"),
            (true, false) => (ui::Name::Alert, color.danger, "failed"),
        };
        let chip = div()
            .id("chat-ended")
            .debug_selector(|| "chat-ended".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(space.s1h)
            .h(t.control.sm.height)
            .px(space.s2h)
            .rounded(t.radius.pill)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.border_strong)
            .bg(color.field)
            .text_role(Role::Quiet, cx)
            .text_color(color.text_muted)
            .child(ui::icon(mark).size(theme::icon::SM).text_color(ink))
            .when(!here, |chip| {
                chip.child(
                    div()
                        .max_w(theme::MENU_WIDTH)
                        .truncate()
                        .text_color(color.text)
                        .font_weight(t.roles.get(Role::Strong).weight)
                        .child(ended.title.clone()),
                )
                .hover(move |chip| chip.bg(color.field_hover))
                .tooltip(ui::tooltip("Open this chat"))
                .on_click(cx.listener(|shell, _, _, cx| shell.open_ended(cx)))
            })
            .child(word);
        if cx.reduce_motion() {
            return Some(chip.into_any_element());
        }
        Some(
            chip.with_animation(
                ("chat-ended-in", ended.number),
                Animation::new(theme::motion::SLOW).with_easing(|t| theme::motion::ENTER.at(t)),
                |chip, t| chip.opacity(t),
            )
            .into_any_element(),
        )
    }
}
