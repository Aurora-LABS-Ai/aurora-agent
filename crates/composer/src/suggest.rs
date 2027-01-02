//! The reply suggestions drum (today's `SuggestDrum`): a few short answers
//! above the box, turned like a wheel. A click puts one in the box; nothing is
//! sent by itself. With "Suggest quick replies" on they are written after each
//! reply (the engine's `native_suggest`); `/suggest` asks for them through the
//! window.

use std::collections::{HashMap, HashSet};

use aurora_chat_model::ChatEvent;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Pixels, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use serde_json::{json, Value};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::drum::{face, Wheel};
use crate::Composer;

/// One wheel notch turns one row: a touchpad sends many small ones.
const STEP_COOLDOWN: Duration = Duration::from_millis(110); // theme-exempt: input rate, not motion

#[derive(Default)]
struct Offer {
    /// Empty while they are being written.
    replies: Rc<Vec<SharedString>>,
    wheel: Wheel,
    /// The pointer is on the row in front.
    lit: bool,
}

#[derive(Default)]
pub(crate) struct Suggest {
    by_chat: HashMap<String, Offer>,
    focus: Option<FocusHandle>,
    stepped: Option<Instant>,
    /// "Suggest quick replies" is on and has a model to run on.
    auto: bool,
    /// Chat id → the run writing its replies; a newer turn drops it.
    runs: HashMap<String, u64>,
    count: u64,
    /// Chats whose running reply the person stopped.
    stopped: HashSet<String>,
}

/// The saved choices of Prompt refine and the composer assists.
const PREFS: &str = "aurora-agent-window-refine";

impl Composer {
    /// Take the saved switch (`client_prefs_get`'s values).
    pub(crate) fn set_reply_prefs(&mut self, values: Option<&Value>) {
        let state = values
            .and_then(|values| values[PREFS].as_str())
            .and_then(|saved| serde_json::from_str::<Value>(saved).ok())
            .map_or(Value::Null, |saved| saved["state"].clone());
        let set = |key: &str| state[key].as_str().is_some_and(|v| !v.trim().is_empty());
        let ready = set("replySuggestModel") || set("llamaDir") && set("modelPath");
        self.suggest.auto = state["replySuggestionsEnabled"] == true && ready;
    }

    /// The person pressed Stop: that reply gets no suggestions.
    pub(crate) fn replies_stopped(&mut self) {
        if let Some(chat) = &self.queue.chat {
            self.suggest.stopped.insert(chat.clone());
        }
    }

    /// After a reply settles, today's quick replies (`maybeSuggestReplies`).
    pub(crate) fn follow_replies(&mut self, event: &ChatEvent, cx: &mut Context<Self>) {
        match event {
            ChatEvent::TurnStarted { chat_id, .. } => {
                self.suggest.stopped.remove(chat_id);
                if self.suggest.runs.remove(chat_id).is_some() {
                    self.set_suggestions(chat_id, Vec::new(), cx);
                }
            }
            ChatEvent::TurnFailed { chat_id, .. } => {
                self.suggest.stopped.remove(chat_id);
            }
            ChatEvent::TurnFinished { chat_id, .. } => {
                if !self.suggest.stopped.remove(chat_id) && self.suggest.auto {
                    self.write_replies(chat_id.clone(), cx);
                }
            }
            _ => {}
        }
    }

    fn write_replies(&mut self, chat: String, cx: &mut Context<Self>) {
        let Some(host) = self.queue.host() else { return };
        self.suggest.count += 1;
        let run = self.suggest.count;
        self.suggest.runs.insert(chat.clone(), run);
        self.suggestions_writing(&chat, cx);
        let id = format!("native-{}-{run}", chrono::Utc::now().timestamp_millis());
        cx.spawn(async move |this, cx| {
            let answer = host.call("native_suggest", json!({ "threadId": chat, "runId": id })).await;
            let _ = this.update(cx, |this, cx| {
                // A newer turn owns the chat now.
                if this.suggest.runs.get(&chat) != Some(&run) {
                    return;
                }
                this.suggest.runs.remove(&chat);
                let replies = match answer {
                    Ok(found) => serde_json::from_value(found).unwrap_or_default(),
                    // As today: no chips, and the reason in the log.
                    Err(error) => {
                        eprintln!("reply suggestions skipped: {error}");
                        Vec::new()
                    }
                };
                this.set_suggestions(&chat, replies, cx);
            });
        })
        .detach();
    }

    /// A run is writing suggestions for `chat`: a quiet line holds their place.
    pub fn suggestions_writing(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.suggest.by_chat.insert(chat.to_string(), Offer::default());
        cx.notify();
    }

    /// What was written for `chat`; an empty list takes the drum away.
    pub fn set_suggestions(&mut self, chat: &str, replies: Vec<String>, cx: &mut Context<Self>) {
        // One line each: the drum draws them as lines.
        let replies: Vec<SharedString> = replies
            .into_iter()
            .map(|reply| reply.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|reply| !reply.is_empty())
            .map(SharedString::from)
            .collect();
        if replies.is_empty() {
            self.suggest.by_chat.remove(chat);
        } else {
            let offer = Offer { replies: Rc::new(replies), ..Offer::default() };
            self.suggest.by_chat.insert(chat.to_string(), offer);
        }
        cx.notify();
    }

    /// A message was sent: its chat's suggestions are old.
    pub(crate) fn spend_suggestions(&mut self) {
        if let Some(chat) = &self.queue.chat {
            self.suggest.by_chat.remove(chat);
        }
    }

    fn turn(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(offer) = self
            .queue
            .chat
            .as_ref()
            .and_then(|chat| self.suggest.by_chat.get_mut(chat))
        else {
            return;
        };
        if offer.replies.len() > 1 {
            let still = theme::get(cx).reduce_motion;
            offer.wheel.turn(if down { 1 } else { -1 }, still, Instant::now());
            cx.notify();
        }
    }

    /// Put the front one in the box. The drum stays: the others are often
    /// wanted after it.
    fn take_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let front = self
            .queue
            .chat
            .as_ref()
            .and_then(|chat| self.suggest.by_chat.get(chat))
            .and_then(|offer| offer.replies.get(offer.wheel.front(offer.replies.len())).cloned());
        if let Some(words) = front {
            self.set_text(&words, window, cx);
            self.focus(window, cx);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        // The transcript must not scroll away under the pointer.
        cx.stop_propagation();
        let down = match event.delta {
            // `Pages`: Windows set to turn a screen at a time.
            ScrollDelta::Lines(by) | ScrollDelta::Pages(by) => by.y < 0.,
            ScrollDelta::Pixels(by) => by.y < Pixels::ZERO,
        };
        if self.suggest.stepped.is_some_and(|at| at.elapsed() < STEP_COOLDOWN) {
            return;
        }
        self.suggest.stepped = Some(Instant::now());
        self.turn(down, cx);
    }

    fn drum_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "up" => self.turn(false, cx),
            "down" => self.turn(true, cx),
            "enter" => self.take_front(window, cx),
            "escape" => self.focus(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Above the box, when no reply is running.
    pub(crate) fn drum(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.running {
            return None;
        }
        let chat = self.queue.chat.clone()?;
        let offer = self.suggest.by_chat.get(&chat)?;
        let (replies, wheel, lit) = (offer.replies.clone(), offer.wheel, offer.lit);
        let focus = self
            .suggest
            .focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let t = theme::get(cx);
        let row = t.control.sm.height;
        // A wheel seen through a slot: a row, and the lean of its neighbours.
        let tall = row * 2.25;
        let count = replies.len();
        let front = wheel.front(count);
        let drum = div()
            .debug_selector(|| "drum".into())
            .relative()
            .flex_none()
            .w_full()
            .h(tall)
            .overflow_hidden()
            .mb(t.space.s1);
        if count == 0 {
            // The same height as the replies, so nothing moves when they land.
            return Some(
                drum.child(
                    div()
                        .debug_selector(|| "drum-writing".into())
                        .absolute()
                        .left(t.space.s3)
                        .right(t.space.s3)
                        .top(tall * 0.5)
                        .h(theme::stroke::HAIRLINE)
                        .bg(t.color.border_strong),
                ),
            );
        }
        let ink = if lit { t.color.text } else { t.color.text_muted };
        let room = (t.space.s3, t.space.s6 * 4.);
        let words = replies[front].clone();
        let face = div()
            .absolute()
            .inset_0()
            .text_role(Role::Name, cx)
            .child(face(replies, wheel, row, ink, t.color.conversation, room));
        // The row in front is the one that can be pressed; its words are the
        // wheel's.
        let hovered = chat.clone();
        let pressed = div()
            .id(("drum-row", front))
            .debug_selector(move || format!("drum-row-{front}"))
            .aria_label(words)
            .absolute()
            .left(room.0)
            .right(room.1)
            .top((tall - row) * 0.5)
            .h(row)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if let Some(offer) = this.suggest.by_chat.get_mut(&hovered) {
                    offer.lit = *over;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| this.take_front(window, cx)));
        let dismiss = ui::icon_button("drum-close", ui::Name::Close, "Dismiss", t.control.xs, cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.suggest.by_chat.remove(&chat);
                cx.notify();
            }));
        let t = theme::get(cx);
        Some(
            drum.track_focus(&focus)
                .on_key_down(cx.listener(Self::drum_key))
                .on_scroll(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
                .child(face)
                .child(pressed)
                .child(
                    div()
                        .absolute()
                        .right(t.space.s2)
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .when(count > 1, |d| {
                            d.child(
                                div()
                                    .text_role(Role::Label, cx)
                                    .font_family(t.code_font.clone())
                                    .text_color(t.color.text_subtle)
                                    .child(format!("{} / {count}", front + 1)),
                            )
                        })
                        .child(div().debug_selector(|| "drum-close".into()).child(dismiss)),
                ),
        )
    }
}
