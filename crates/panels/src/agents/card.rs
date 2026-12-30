//! One agent's card beside the icon rail (`SubagentRailCard.tsx`): the list's
//! own tail of recent steps, thoughts folded, following what the agent does.
//! The rail decides where it sits and whether it is pinned.
use aurora_theme::{Role, TextRole};
use super::model::{clock, now, tokens};
use super::Agents;
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// What the person asked of a card.
pub enum CardEvent {
    TogglePin,
    Close,
    OpenTab,
}

#[derive(Default)]
pub(crate) struct State {
    pub pinned: bool,
    /// Pinning this one would pass the cap.
    pub pin_full: bool,
}

impl EventEmitter<CardEvent> for Agents {}

impl Agents {
    /// A card for `agent` of the conversation `parent`.
    pub(crate) fn card_of(
        host: Arc<dyn Host>,
        parent: String,
        agent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut card = Self::new(
            host,
            parent,
            Some(agent),
            WeakEntity::new_invalid(),
            Default::default(),
            window,
            cx,
        );
        card.card = Some(State::default());
        card
    }

    pub(crate) fn set_pinned(&mut self, pinned: bool, pin_full: bool, cx: &mut Context<Self>) {
        if let Some(card) = &mut self.card {
            if (card.pinned, card.pin_full) != (pinned, pin_full) {
                *card = State { pinned, pin_full };
                cx.notify();
            }
        }
    }

    /// Whether the tail is grown ("Show more"), which is saved with the pins.
    pub(crate) fn grown(&self) -> Option<bool> {
        let id = self.only.as_ref()?;
        self.children.get(id).map(|c| c.tail.more)
    }

    pub(crate) fn set_grown(&mut self, more: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.only.clone() {
            self.children.entry(id).or_default().tail.more = more;
            cx.notify();
        }
    }

    pub(super) fn card_view(&mut self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let c = t.color;
        let frame = div()
            .flex()
            .flex_col()
            .w(theme::MENU_WIDTH * 1.8)
            .rounded(t.radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(c.border_strong)
            .bg(c.popover)
            .shadow(t.shadow.control.clone())
            .text_role(Role::Name, cx)
            .text_color(c.text);
        let Some(agent) = self.rows.first() else {
            let words = self.error.clone().unwrap_or_else(|| "Loading…".into());
            return frame.p(t.space.s3).text_color(c.text_muted).child(words);
        };
        let (label, running) = (agent.label().to_owned(), agent.running());
        let description = agent.description.trim().to_owned();
        let outcome = match agent.status.as_str() {
            "running" => "Running".to_owned(),
            "completed" => "Finished".to_owned(),
            "killed" => "Stopped".to_owned(),
            _ => agent
                .error
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .unwrap_or("Failed")
                .to_owned(),
        };
        let mut facts = vec![outcome, clock(agent.elapsed(now()))];
        if let Some(n) = agent.context_tokens.filter(|n| *n > 0) {
            facts.push(format!("{} ctx", tokens(n)));
        }
        if let Some(model) = agent.model_name() {
            facts.push(model.to_owned());
        }
        let letter = label
            .chars()
            .find(|c| c.is_alphanumeric())
            .map_or_else(|| "A".into(), |c| c.to_uppercase().collect());
        let mark = tile(&agent.status, letter, cx);
        let id = agent.agent_id.clone();
        let state = self.card.as_ref().map(|s| (s.pinned, s.pin_full));
        let (pinned, pin_full) = state.unwrap_or_default();
        let control = t.control.sm;
        let pin_words = if pinned {
            "Unpin"
        } else if pin_full {
            "Three cards are pinned. Unpin one to pin this."
        } else {
            "Keep this card open"
        };
        let button = |name: &'static str, icon, words: String, cx: &App| {
            ui::icon_button(name, icon, words, control, cx)
        };
        let mut actions = div().flex().flex_none().items_center();
        if running {
            actions = actions.child(self.stop_button(0, cx));
        }
        actions = actions
            .child(
                button("card-tab", ui::Name::External, format!("Open {label} in its own tab"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CardEvent::OpenTab))),
            )
            .child(
                button("card-pin", ui::Name::Pin, pin_words.to_owned(), cx)
                    .when(pinned, |b| b.text_color(c.accent))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CardEvent::TogglePin))),
            )
            .child(
                button("card-close", ui::Name::Close, format!("Close {label}"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CardEvent::Close))),
            );
        let head = div()
            .flex()
            .items_center()
            .gap(t.space.s2h)
            .pl(t.space.s3)
            .pr(t.space.s2)
            .pt(t.space.s2h)
            .pb(t.space.s2)
            .child(mark)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(t.space.s1h)
                            .text_role(Role::Name, cx)
                            .truncate()
                            .child(
                                div()
                                    .flex_none()
                                    .text_role(Role::Strong, cx)
                                    .child(label.clone()),
                            )
                            .when(!description.is_empty() && description != label, |d| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(c.text_muted)
                                        .child(description),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(c.text_subtle)
                            .child(facts.join(" · ")),
                    ),
            )
            .child(actions);
        let error = self.children.get(&id).and_then(|child| child.error.clone());
        let body = match error {
            Some(error) => ui::inline_error(error, cx).into_any_element(),
            None if self.children.contains_key(&id) => self.tail(0, &id, &label, cx),
            None => div().into_any_element(),
        };
        let body = div()
            .border_t(theme::stroke::HAIRLINE)
            .border_color(c.border)
            .px(t.space.s3)
            .pt(t.space.s1h)
            .pb(t.space.half)
            .child(body);
        frame.child(head).child(body).when(!pinned, |d| {
            d.child(
                div()
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(c.border)
                    .px(t.space.s3)
                    .py(t.space.s1h)
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_subtle)
                    .text_role(Role::Help, cx)
                    .child("Double-click its icon to keep this open."),
            )
        })
    }
}

/// The letter tile on a card's head and in the "+N" list, inked by how the
/// agent ended.
pub(crate) fn tile(status: &str, letter: String, cx: &App) -> Div {
    let t = theme::get(cx);
    let c = t.color;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(t.control.sm.height)
        .rounded(t.radius.sm)
        .border(theme::stroke::HAIRLINE)
        .border_color(c.border_strong)
        .bg(c.surface_elevated)
        .text_role(Role::Quiet, cx)
                .text_color(match status {
            "failed" => c.danger,
            "killed" => c.text_subtle,
            _ => c.text,
        })
        .child(letter)
}
