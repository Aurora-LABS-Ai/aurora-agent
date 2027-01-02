//! A message the person sent while a turn ran: one line among the steps, like a
//! tool's (Alvan's pick 3 of `aurora-mid-turn-message-designs.html`,
//! 2027-01-02).
//!
//! It is there the moment it is sent, under the last thing that was done, and
//! stays last until the model reads it. Until then it has "Edit" and ×, and is
//! changed in its own place, never in the message box. Read, it gets its tick
//! and stays where it is. The message box keeps the message itself: the window
//! tells this view what waits ([`TranscriptView::set_waiting`]) and the message
//! box what the person did ([`TranscriptEvent::Waiting`]).

use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, Picture};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{self as ui, Name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{row_button, TranscriptEvent, TranscriptView};
use crate::chat::id_of;
use crate::copy::copy_button;
use crate::mentions::Chip;
use crate::work_log::entries::Entry;
use crate::work_log::model::{NoteKind, Row};

/// A message that waits for the model.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub text: String,
    pub pictures: Vec<Picture>,
    pub chips: Vec<Chip>,
    /// The model does not get it while it is being changed.
    pub held: bool,
}

/// What the person did with the message that waits.
#[derive(Clone, Debug, PartialEq)]
pub enum WaitingAsk {
    /// Hold it back: it is about to be changed.
    Edit,
    /// Let it go with these words.
    Send(String),
    /// Let it go as it was.
    Keep,
    /// It is not to be sent at all.
    TakeBack,
}

/// The line of one chat.
pub(super) struct Line {
    /// Another one for each message, so nothing drawn for the last one stays.
    id: String,
    told: Waiting,
    editor: Option<Editor>,
    /// Sent while it is being changed: goes under the words in the editor.
    more: Vec<String>,
    /// Nothing waits any more, by the message box.
    leaving: bool,
}

struct Editor {
    words: Entity<ui::TextareaState>,
    _heard: Subscription,
}

const MAX_ROWS: usize = 10;
/// The message box hears that a message went in a moment before the chat has it.
/// Until then the line stays, or it would be gone and come back.
const MAY_STILL_COME: Duration = Duration::from_millis(400); // theme-exempt: a wait, not motion

fn same_words(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

impl TranscriptView {
    /// What waits in a chat, and `None` when nothing does.
    pub fn set_waiting(&mut self, chat: &str, waiting: Option<Waiting>, cx: &mut Context<Self>) {
        let Some(new) = waiting else {
            let Some(line) = self.waits.get_mut(chat) else { return };
            line.leaving = true;
            let (chat, id) = (chat.to_string(), line.id.clone());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(MAY_STILL_COME).await;
                // Fails only once the window is gone.
                this.update(cx, |this, cx| {
                    if this.waits.get(&chat).is_some_and(|line| line.leaving && line.id == id) {
                        this.forget_waiting(&chat, cx);
                    }
                })
                .ok();
            })
            .detach();
            return;
        };
        match self.waits.get_mut(chat) {
            Some(line) => {
                line.leaving = false;
                if line.told == new {
                    return;
                }
                if !new.held {
                    line.editor = None;
                } else if let (Some(_), Some(more)) = (&line.editor, new.text.strip_prefix(&line.told.text)) {
                    line.more.extend(Some(more.trim_start_matches('\n').to_string()).filter(|more| !more.is_empty()));
                }
                line.told = new;
            }
            None => {
                self.waited += 1;
                let id = format!("waiting:{}", self.waited);
                let line = Line { id, told: new, editor: None, more: Vec::new(), leaving: false };
                self.waits.insert(chat.to_string(), line);
            }
        }
        self.waiting_changed(chat, cx);
    }

    /// The pills of what waits, beside those of the messages that were sent.
    pub(super) fn chips_that_wait(&mut self) {
        let own = self.waits.values().map(|line| (line.id.clone(), line.told.chips.clone()));
        self.chips.extend(own);
    }

    fn waiting_changed(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.chips_that_wait();
        if self.chat.id == chat {
            self.rebuild(cx);
            self.remeasure();
            cx.notify();
        }
    }

    pub(super) fn forget_waiting(&mut self, chat: &str, cx: &mut Context<Self>) {
        if let Some(line) = self.waits.remove(chat) {
            self.chips.remove(&line.id);
            self.waiting_changed(chat, cx);
        }
    }

    /// The row of the message that waits in the open chat.
    pub(super) fn waiting_row(&self) -> Option<Entry> {
        let line = self.waits.get(&self.chat.id)?;
        Some(Entry::Row(Row::Note {
            id: line.id.clone(),
            kind: NoteKind::Said,
            title: "You".into(),
            text: line.told.text.as_str().into(),
        }))
    }

    /// The model has read it: the message of this event takes the line's place
    /// in the same step. It did not arrive, it was there.
    pub(super) fn waiting_was_read(&mut self, event: &ChatEvent, cx: &mut Context<Self>) {
        let ChatEvent::ItemUpsert { chat_id, item: Item::User { id, text, .. } } = event else { return };
        let read = *chat_id == self.chat.id
            && self.waits.get(chat_id).is_some_and(|line| !line.told.held && same_words(&line.told.text, text))
            && !self.chat.items.iter().any(|item| id_of(item) == id);
        if read {
            self.here.insert(id.clone());
            self.forget_waiting(chat_id, cx);
        }
    }

    fn ask_about_waiting(&mut self, what: WaitingAsk, cx: &mut Context<Self>) {
        let chat_id = self.chat.id.clone();
        if let Some(line) = self.waits.get_mut(&chat_id) {
            match &what {
                WaitingAsk::Edit => {}
                WaitingAsk::Send(text) => {
                    line.told.text = text.trim().to_string();
                    (line.told.held, line.editor) = (false, None);
                }
                WaitingAsk::Keep => (line.told.held, line.editor) = (false, None),
                WaitingAsk::TakeBack => self.forget_waiting(&chat_id, cx),
            }
            self.waiting_changed(&chat_id, cx);
        }
        cx.emit(TranscriptEvent::Waiting { chat_id, what });
    }

    fn send_changed(&mut self, cx: &mut Context<Self>) {
        let Some(line) = self.waits.get(&self.chat.id) else { return };
        let Some(editor) = &line.editor else { return };
        let text = editor.words.read(cx).value().to_string();
        if !text.trim().is_empty() || !line.told.pictures.is_empty() {
            self.ask_about_waiting(WaitingAsk::Send(text), cx);
        }
    }

    /// The words in an editor, made the first time the line is drawn as held:
    /// it needs the window. It stays with its chat, so what was typed is there
    /// when the person comes back to it.
    fn waiting_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<ui::TextareaState>> {
        let line = self.waits.get_mut(&self.chat.id).filter(|line| line.told.held)?;
        let more = std::mem::take(&mut line.more);
        if let Some(editor) = &line.editor {
            let words = editor.words.clone();
            if !more.is_empty() {
                words.update(cx, |words, cx| {
                    let all = std::iter::once(words.value().to_string()).chain(more).collect::<Vec<_>>().join("\n");
                    words.set_value(all, window, cx);
                });
            }
            return Some(words);
        }
        let text = line.told.text.clone();
        let words = cx.new(|cx| ui::TextareaState::new(window, cx).auto_grow(1, MAX_ROWS).submit_on_enter(true));
        words.update(cx, |words, cx| {
            words.set_value(text, window, cx);
            let end = words.value().len();
            words.set_selected_range(end..end, cx);
        });
        let heard = cx.subscribe(&words, |view, _, event: &ui::InputEvent, cx| match event {
            ui::InputEvent::PressEnter { shift: false, .. } => view.send_changed(cx),
            // It may be another height now.
            ui::InputEvent::Change => {
                view.remeasure();
                cx.notify();
            }
            _ => {}
        });
        // Not while the window is being drawn.
        let typing = words.clone();
        window.defer(cx, move |window, cx| typing.update(cx, |words, cx| words.focus(window, cx)));
        if let Some(line) = self.waits.get_mut(&self.chat.id) {
            line.editor = Some(Editor { words: words.clone(), _heard: heard });
        }
        Some(words)
    }

    /// The line, waiting, being changed or read.
    pub(super) fn said(
        &mut self,
        id: &str,
        text: &str,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let waiting = self.waits.get(&self.chat.id).filter(|line| line.id == id).map(|line| line.told.pictures.clone());
        let waits = waiting.is_some();
        let pictures = waiting.or_else(|| {
            self.chat.items.iter().rev().find_map(|item| match item {
                Item::User { id: other, pictures, .. } if other == id => Some(pictures.clone()),
                _ => None,
            })
        });
        let tiles = pictures
            .filter(|pictures| !pictures.is_empty())
            .map(|pictures| self.pictures.tiles(id, &pictures, cx).into_any_element());
        let editor = if waits { self.waiting_editor(window, cx) } else { None };
        if let Some(editor) = editor {
            return self.line_being_changed(id, editor, tiles, width, cx);
        }

        let text = SharedString::from(text.to_string());
        let words = (!text.is_empty()).then(|| self.message_words(id, text.clone(), cx));
        let who = self.user_label.clone().map_or_else(|| SharedString::from("you"), |label| label);
        let t = theme::get(cx);
        let (color, space, row) = (t.color, t.space, t.control.md.height);
        let strong = t.roles.get(Role::Strong);
        let air = ((row - strong.size * strong.line) / 2.0).max(px(0.0));
        let end = if waits {
            let size = t.control.xs;
            let edit = row_button("waiting-edit".into(), "Edit", false, cx)
                .on_click(cx.listener(|view, _, _, cx| view.ask_about_waiting(WaitingAsk::Edit, cx)));
            let drop = ui::icon_button("waiting-drop", Name::Close, "Take it back", size, cx)
                .on_click(cx.listener(|view, _, _, cx| view.ask_about_waiting(WaitingAsk::TakeBack, cx)));
            div()
                .flex()
                .items_center()
                .gap(space.s2)
                .child(div().debug_selector(|| "waiting-edit".into()).child(edit))
                .child(div().debug_selector(|| "waiting-drop".into()).child(drop))
        } else {
            let copy = copy_button(SharedString::from(format!("copy-user:{id}")), text, window, cx);
            let shown = self.options.actions_visible;
            div()
                .when(!shown, |this| this.opacity(0.).group_hover("said", |this| this.opacity(1.)))
                .child(copy)
        };
        let name = id.to_string();
        // What stands beside the words stands beside their first line.
        let beside = || div().flex_none().h(row).flex().items_center();
        div()
            .group("said")
            .debug_selector(move || format!("user-{name}"))
            .flex()
            .items_start()
            .gap(space.s2)
            .w(width)
            .min_h(row)
            .px(space.s1)
            .child(beside().child(line_mark(!waits, cx)))
            .child(beside().child(ui::icon(Name::Message).size(theme::icon::LG).text_color(color.text_muted)))
            .child(
                div()
                    .flex_initial()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(space.s1h)
                    .py(air)
                    .text_role(Role::Strong, cx)
                    .text_color(color.text)
                    .children(tiles)
                    .children(words),
            )
            .child(
                beside()
                    .text_role(Role::Quiet, cx)
                    .text_color(color.text_muted)
                    .child(if waits { SharedString::from(format!("{who}, waiting")) } else { who }),
            )
            .child(div().flex_1())
            .child(beside().child(end))
            .into_any_element()
    }

    /// The same line with its words in a field, in the same place.
    fn line_being_changed(
        &self,
        id: &str,
        words: Entity<ui::TextareaState>,
        tiles: Option<AnyElement>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let (color, space, row) = (t.color, t.space, t.control.md.height);
        let ready = !words.read(cx).value().trim().is_empty() || tiles.is_some();
        let keep = ui::icon_button("waiting-keep", Name::Close, "Keep it as it was", t.control.xs, cx)
            .on_click(cx.listener(|view, _, _, cx| view.ask_about_waiting(WaitingAsk::Keep, cx)));
        let send = ui::send_button("waiting-send", "Send the changed message", ready, t.control.sm.height, cx)
            .on_click(cx.listener(|view, _, _, cx| view.send_changed(cx)));
        let name = id.to_string();
        let beside = || div().flex_none().h(row).flex().items_center();
        div()
            .debug_selector(move || format!("user-{name}"))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    view.ask_about_waiting(WaitingAsk::Keep, cx);
                }
            }))
            .flex()
            .items_start()
            .gap(space.s2)
            .w(width)
            .min_h(row)
            // With its edge, as far in as the line without one.
            .px(space.s1 - theme::stroke::HAIRLINE)
            .text_role(Role::Strong, cx)
            .text_color(color.text)
            .rounded(t.radius.sm)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.accent)
            .bg(color.field)
            .child(beside().child(line_mark(false, cx)))
            .child(beside().child(ui::icon(Name::Message).size(theme::icon::LG).text_color(color.text_muted)))
            .child(
                div()
                    .debug_selector(|| "waiting-words".into())
                    .flex_1()
                    .min_w_0()
                    .min_h(row)
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(space.s1h)
                    .children(tiles)
                    .child(ui::text_area(&words).bare()),
            )
            .child(beside().child(div().debug_selector(|| "waiting-keep".into()).child(keep)))
            .child(beside().child(div().debug_selector(|| "waiting-send".into()).child(send)))
            .into_any_element()
    }
}

/// The tick of a message that was read, or its empty place.
fn line_mark(read: bool, cx: &App) -> Div {
    let color = theme::get(cx).color;
    div().size(theme::icon::LG).flex_none().flex().items_center().justify_center().when(read, |this| {
        this.child(ui::icon(Name::CheckBold).size(theme::icon::MD).text_color(color.added_quiet))
    })
}
