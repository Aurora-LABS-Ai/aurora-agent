//! Words sent while a reply runs. The engine holds them and the model reads
//! them at its next tool result. They are not drawn here: the chat shows them
//! at once, as the last line of the work (Alvan's pick 3 of
//! `aurora-mid-turn-message-designs.html`, 2027-01-02), and the window carries
//! what the person does with that line back to [`Composer::hold_waiting`],
//! [`Composer::send_waiting`] and [`Composer::drop_waiting`].
//!
//! While the line is being changed the message is held: it is taken out of the
//! engine, so the model never reads half of it. A reply that ends first sends
//! what waited as the next message, and a held one once it is let go.

use std::collections::HashMap;
use std::sync::Arc;

use aurora_host::Host;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use gpui_kit::{Context, Image, ImageFormat, Task, Window};
use serde_json::{json, Value};

use crate::{Attached, Composer, ComposerEvent};

#[derive(Default)]
pub struct Queue {
    host: Option<Arc<dyn Host>>,
    pub(crate) chat: Option<String>,
    /// What waits, per chat.
    cards: HashMap<String, Card>,
    /// What the waiting message's `/` pills attach, for when it has to go out
    /// as the next message instead.
    attached: HashMap<String, Attached>,
    pub(crate) error: Option<String>,
    events: Option<Task<()>>,
}

#[derive(Clone, Default)]
struct Card {
    text: String,
    pictures: Vec<Vec<u8>>,
    /// Taken out of the engine while the person changes it.
    held: bool,
    /// How many of its messages are shown already and on their way to the engine.
    going: usize,
}

/// The message that waits in a chat, for whoever draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub text: String,
    /// Its pills and pictures.
    pub attached: Attached,
    /// The person is changing it: the model does not get it meanwhile.
    pub held: bool,
}

impl Queue {
    pub fn enabled(&self) -> bool {
        self.host.is_some() && self.chat.is_some()
    }

    /// The engine, once the window has handed it over.
    pub(crate) fn host(&self) -> Option<Arc<dyn Host>> {
        self.host.clone()
    }

    /// `pickedElements` of the message waiting on the open chat.
    pub(crate) fn waiting_elements(&self) -> &[Value] {
        self.chat
            .as_ref()
            .and_then(|chat| self.attached.get(chat))
            .and_then(|attached| attached.context.as_ref())
            .and_then(|context| context["pickedElements"].as_array())
            .map_or(&[], Vec::as_slice)
    }

    fn drop_card(&mut self, chat: &str) {
        self.cards.remove(chat);
        self.attached.remove(chat);
    }

    /// What the engine says waits. It knows nothing of a message that is held,
    /// or still on its way there.
    fn put(&mut self, chat: &str, waiting: &Value) {
        if self.cards.get(chat).is_some_and(|card| card.held || card.going > 0) {
            return;
        }
        match waiting["text"].as_str() {
            Some(text) => {
                let card = Card { text: text.to_string(), pictures: pictures_of(waiting), ..Card::default() };
                self.cards.insert(chat.to_string(), card);
            }
            // It went in already, or was taken back.
            None => self.drop_card(chat),
        }
    }
}

/// The second message's elements follow the first's, numbered on from them.
fn join_elements(into: &mut Value, more: &Value) {
    let Some(new) = more["pickedElements"].as_array() else { return };
    let mut all = into["pickedElements"].as_array().cloned().unwrap_or_default();
    for entry in new {
        let mut entry = entry.clone();
        entry["index"] = (all.len() + 1).into();
        all.push(entry);
    }
    into["pickedElements"] = all.into();
}

/// A second message's pills join the first's, each once.
fn join(into: &mut Attached, more: Attached) {
    let add = |list: &mut Vec<String>, more: Vec<String>| {
        for item in more {
            if !list.contains(&item) {
                list.push(item);
            }
        }
    };
    add(&mut into.skill_keys, more.skill_keys);
    add(&mut into.rule_files, more.rule_files);
    into.chips.extend(more.chips);
    if let Some(more) = more.context {
        match &mut into.context {
            None => into.context = Some(more),
            Some(context) => {
                if let (Some(servers), Some(new)) =
                    (context["mcpServers"].as_array_mut(), more["mcpServers"].as_array())
                {
                    servers.extend(new.iter().cloned());
                }
                if more["imageRequested"] == true {
                    context["imageRequested"] = true.into();
                }
                join_elements(context, &more);
            }
        }
    }
}

fn pictures_of(waiting: &Value) -> Vec<Vec<u8>> {
    waiting["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| STANDARD.decode(p.as_str()?).ok())
        .collect()
}

/// Two messages that wait are one, as the engine joins them.
fn joined(first: &str, second: &str) -> String {
    match (first.is_empty(), second.is_empty()) {
        (true, _) => second.to_string(),
        (_, true) => first.to_string(),
        _ => format!("{first}\n{second}"),
    }
}

/// What the engine link's `native_enqueue` takes.
fn to_engine(chat: &str, text: &str, pictures: &[Vec<u8>], attached: &Attached, workspace: Option<String>) -> Value {
    let pictures: Vec<String> = pictures.iter().map(|file| STANDARD.encode(file)).collect();
    json!({ "threadId": chat, "text": text, "pictures": pictures,
        "skillKeys": attached.skill_keys, "ruleFiles": attached.rule_files,
        "chips": attached.chips, "context": attached.context, "workspace": workspace })
}

impl Composer {
    /// Let a message be sent while a reply runs. Needs the chat's id from
    /// [`Composer::set_chat`]; the engine link answers the commands.
    pub fn accept_queued(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        let events = host.events("agent_event");
        self.queue.host = Some(host);
        self.read_refine(cx);
        self.queue.events = Some(cx.spawn(async move |this, cx| {
            while let Ok(payload) = events.recv().await {
                if payload["event"]["type"] != "queued_message_injected" {
                    continue;
                }
                if this.update(cx, |this, cx| this.refresh_queued(cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// The open chat, and what waits in it. Told by [`ComposerEvent::Waiting`].
    pub fn waiting(&self) -> Option<(String, Option<Waiting>)> {
        let chat = self.queue.chat.clone()?;
        let waiting = self.queue.cards.get(&chat).map(|card| {
            let mut attached = self.queue.attached.get(&chat).cloned().unwrap_or_default();
            attached.pictures = card.pictures.clone();
            Waiting { text: card.text.clone(), attached, held: card.held }
        });
        Some((chat, waiting))
    }

    fn tell_waiting(&mut self, cx: &mut Context<Self>) {
        cx.emit(ComposerEvent::Waiting);
        cx.notify();
    }

    /// Ask the engine what still waits for the open chat.
    pub(crate) fn refresh_queued(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let answer = host.call("native_queued", json!({ "threadId": chat })).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                if let Ok(waiting) = answer {
                    this.queue.put(&chat, &waiting);
                    this.tell_waiting(cx);
                }
            });
        })
        .detach();
    }

    /// Queue what is in the box for the running reply.
    pub(crate) fn queue_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pictures = !self.tray.staged.is_empty();
        if !self.queue.enabled() || !(self.has_words(cx) || pictures) {
            return;
        }
        if pictures && !self.sees_pictures(cx) {
            self.warn(crate::pictures::NO_VISION, cx);
            return;
        }
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        let text = self.words_with_folders(cx);
        let mut attached = self.collect_attached(cx);
        if let Some(entries) = attached.context.as_ref().and_then(|c| c["pickedElements"].as_array()) {
            attached.chips.extend(Self::element_chips(entries));
        }
        let workspace = self.picker.root().map(str::to_string);
        let box_before = self.input.read(cx).value().to_string();
        let content_before = self.input.read(cx).content();
        let files: Vec<Vec<u8>> = self.tray.staged.drain(..).map(|i| i.bytes.clone()).collect();
        self.set_text("", window, cx);
        self.queue.error = None;

        // In the chat now, not once the engine has read everything it needs.
        let before = (self.queue.cards.get(&chat).cloned(), self.queue.attached.get(&chat).cloned());
        let args = to_engine(&chat, &text, &files, &attached, workspace);
        join(self.queue.attached.entry(chat.clone()).or_default(), attached);
        let card = self.queue.cards.entry(chat.clone()).or_default();
        card.text = joined(&card.text, &text);
        card.pictures.extend(files.iter().cloned());
        if card.held {
            // It goes with the one that is being changed.
            return self.tell_waiting(cx);
        }
        card.going += 1;
        self.tell_waiting(cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = host.call("native_enqueue", args).await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(waiting) => this.taken_in(&chat, &waiting, cx),
                    Err(error) => {
                        this.queue.error = Some(format!("The message could not be queued: {error}"));
                        let (card, attached) = before;
                        this.queue.drop_card(&chat);
                        this.queue.cards.extend(card.map(|card| (chat.clone(), card)));
                        this.queue.attached.extend(attached.map(|attached| (chat.clone(), attached)));
                        let empty = this.input.read(cx).value().is_empty();
                        this.give_back(&box_before, files, window, cx);
                        // With nothing typed since, the box goes back exactly, pills and all.
                        if empty {
                            this.fill_box(content_before, window, cx);
                        }
                        this.tell_waiting(cx);
                        // Another one may have gone in meanwhile.
                        this.refresh_queued(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The engine has the message now.
    fn taken_in(&mut self, chat: &str, waiting: &Value, cx: &mut Context<Self>) {
        if let Some(card) = self.queue.cards.get_mut(chat) {
            card.going = card.going.saturating_sub(1);
        }
        self.queue.put(chat, waiting);
        self.tell_waiting(cx);
        // The reply may have ended while it was on its way.
        if !self.running {
            self.flush_queued(cx);
        }
    }

    /// Words and pictures back into the box, under what is typed there.
    fn give_back(&mut self, text: &str, files: Vec<Vec<u8>>, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.input.read(cx).value().to_string();
        let joined = if draft.is_empty() { text.to_string() } else { format!("{draft}\n{text}") };
        self.set_text(&joined, window, cx);
        for file in files {
            self.tray.staged.push(Arc::new(Image::from_bytes(format_of(&file), file)));
        }
    }

    /// "Edit" on the waiting line: the model must not read it meanwhile.
    pub fn hold_waiting(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        if self.queue.cards.get(&chat).is_none_or(|card| card.held || card.going > 0) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let answer = host.call("native_take_queued", json!({ "threadId": chat })).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(waiting) => {
                        this.queue.put(&chat, &waiting);
                        // Gone when the model was quicker: then it is read.
                        if let Some(card) = this.queue.cards.get_mut(&chat) {
                            card.held = true;
                        }
                    }
                    Err(error) => this.queue.error = Some(error),
                }
                this.tell_waiting(cx);
            });
        })
        .detach();
    }

    /// Let the held message go, with the words it has now or (`None`) as it
    /// was.
    pub fn send_waiting(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        let Some(card) = self.queue.cards.get_mut(&chat).filter(|card| card.held) else { return };
        if let Some(text) = text {
            card.text = text.trim().to_string();
        }
        if card.text.is_empty() && card.pictures.is_empty() {
            return self.drop_waiting(cx);
        }
        card.held = false;
        if !self.running {
            return self.send_next(&chat, cx);
        }
        card.going += 1;
        let attached = self.queue.attached.get(&chat).cloned().unwrap_or_default();
        let workspace = self.picker.root().map(str::to_string);
        let args = to_engine(&chat, &card.text, &card.pictures, &attached, workspace);
        self.queue.error = None;
        self.tell_waiting(cx);
        cx.spawn(async move |this, cx| {
            let answer = host.call("native_enqueue", args).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| match answer {
                Ok(waiting) => this.taken_in(&chat, &waiting, cx),
                Err(error) => {
                    this.queue.error = Some(format!("The message could not be queued: {error}"));
                    // Nothing is lost: it stands there to be sent again.
                    if let Some(card) = this.queue.cards.get_mut(&chat) {
                        (card.held, card.going) = (true, card.going.saturating_sub(1));
                    }
                    this.tell_waiting(cx);
                }
            });
        })
        .detach();
    }

    /// × on the waiting line.
    pub fn drop_waiting(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        let Some(held) = self.queue.cards.get(&chat).map(|card| card.held) else { return };
        self.queue.drop_card(&chat);
        self.tell_waiting(cx);
        if held {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Err(error) = host.call("native_take_queued", json!({ "threadId": chat })).await else { return };
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.queue.error = Some(error);
                this.refresh_queued(cx);
            });
        })
        .detach();
    }

    /// What waited is the next message: the reply is over.
    fn send_next(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(card) = self.queue.cards.remove(chat) else { return };
        self.attached = self.queue.attached.remove(chat).unwrap_or_default();
        self.attached.pictures = card.pictures;
        // In this order the message takes the line's place in one step.
        cx.emit(ComposerEvent::Send(card.text));
        self.tell_waiting(cx);
    }

    /// The reply ended with a message still waiting: send it as the next one.
    pub(crate) fn flush_queued(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        if self.queue.cards.get(&chat).is_none_or(|card| card.held || card.going > 0) {
            return;
        }
        cx.spawn(async move |this, cx| {
            // The window may still be switching chats in the same update.
            let still = this.read_with(cx, |this, _| {
                !this.running && this.ready && this.queue.chat.as_ref() == Some(&chat)
            });
            if !matches!(still, Ok(true)) {
                return;
            }
            let answer = host.call("native_take_queued", json!({ "threadId": chat })).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(waiting) => {
                        this.queue.put(&chat, &waiting);
                        match this.queue.cards.contains_key(&chat) {
                            true => this.send_next(&chat, cx),
                            false => this.tell_waiting(cx),
                        }
                    }
                    Err(error) => {
                        this.queue.error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

/// Queued pictures come back as the engine's JPEG; one that never left the box
/// keeps what it was.
fn format_of(bytes: &[u8]) -> ImageFormat {
    match bytes {
        [0x89, b'P', ..] => ImageFormat::Png,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [b'R', b'I', b'F', b'F', ..] => ImageFormat::Webp,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        _ => ImageFormat::Jpeg,
    }
}
