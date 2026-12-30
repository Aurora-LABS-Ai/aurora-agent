//! Words sent while a reply runs. The engine holds them and the model reads
//! them at its next tool result; until then a card above the box shows them,
//! with today's pencil (back into the box) and ×. A reply that ends first
//! leaves the card, and its message goes out as the next one.

use std::collections::HashMap;
use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use gpui_kit::{
    div, Animation, AnimationExt as _, Context, Image, ImageFormat, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, Task, Window,
};
use serde_json::{json, Value};

use crate::{Attached, Composer, ComposerEvent};

#[derive(Default)]
pub struct Queue {
    host: Option<Arc<dyn Host>>,
    pub(crate) chat: Option<String>,
    /// What waits, per chat: the words and how many pictures.
    cards: HashMap<String, (String, usize)>,
    /// What the waiting message's `/` pills attach, for when it has to go out
    /// as the next message instead.
    attached: HashMap<String, Attached>,
    pub(crate) error: Option<String>,
    events: Option<Task<()>>,
    /// The card that was just taken, drawn once more while it fades.
    leaving: Option<(String, Shown)>,
    retiring: Option<Task<()>>,
}

/// What a card says.
#[derive(Clone)]
struct Shown {
    text: String,
    pictures: usize,
    pills: Vec<String>,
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

    fn card(&self) -> Option<&(String, usize)> {
        self.cards.get(self.chat.as_ref()?)
    }

    fn shown(&self, chat: &str) -> Option<Shown> {
        let (text, pictures) = self.cards.get(chat)?.clone();
        let pills = self
            .attached
            .get(chat)
            .into_iter()
            .flat_map(|a| &a.chips)
            .filter_map(|chip| chip["title"].as_str().map(str::to_string))
            .collect();
        Some(Shown { text, pictures, pills })
    }

    fn drop_card(&mut self, chat: &str) {
        if self.chat.as_deref() == Some(chat) {
            if let Some(shown) = self.shown(chat) {
                self.leaving = Some((chat.to_string(), shown));
                self.retiring = None;
            }
        }
        self.cards.remove(chat);
        self.attached.remove(chat);
    }

    fn put(&mut self, chat: &str, waiting: &Value) {
        match waiting["text"].as_str() {
            Some(text) => {
                let pictures = waiting["pictures"].as_array().map_or(0, Vec::len);
                self.cards.insert(chat.to_string(), (text.to_string(), pictures));
                self.leaving = None;
                self.retiring = None;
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

    /// Ask the engine what still waits for the open chat.
    pub(crate) fn refresh_queued(&mut self, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let answer = host.call("native_queued", json!({ "threadId": chat })).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                if let Ok(waiting) = answer {
                    this.queue.put(&chat, &waiting);
                    cx.notify();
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
        let encoded: Vec<String> = files.iter().map(|f| STANDARD.encode(f)).collect();
        self.set_text("", window, cx);
        self.queue.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let args = json!({ "threadId": chat, "text": text, "pictures": encoded,
                "skillKeys": attached.skill_keys, "ruleFiles": attached.rule_files,
                "chips": attached.chips, "context": attached.context, "workspace": workspace });
            let answer = host.call("native_enqueue", args).await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(waiting) => {
                        join(this.queue.attached.entry(chat.clone()).or_default(), attached);
                        this.queue.put(&chat, &waiting);
                    }
                    Err(error) => {
                        this.queue.error = Some(format!("The message could not be queued: {error}"));
                        let empty = this.input.read(cx).value().is_empty();
                        this.give_back(&box_before, files, window, cx);
                        // With nothing typed since, the box goes back exactly, pills and all.
                        if empty {
                            this.fill_box(content_before, window, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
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

    /// The pencil (`edit`) and ×.
    fn take_back(&mut self, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let answer = host.call("native_take_queued", json!({ "threadId": chat })).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(waiting) => {
                        let elements = this.queue.waiting_elements().to_vec();
                        this.queue.drop_card(&chat);
                        if let Some(text) = waiting["text"].as_str().filter(|_| edit) {
                            this.give_back(text, pictures_of(&waiting), window, cx);
                            this.restore_elements(&elements, window, cx);
                            this.focus(window, cx);
                        }
                    }
                    Err(error) => this.queue.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The reply ended with a message still waiting: send it as the next one.
    pub(crate) fn flush_queued(&mut self, cx: &mut Context<Self>) {
        if self.queue.card().is_none() {
            return;
        }
        let (Some(host), Some(chat)) = (self.queue.host.clone(), self.queue.chat.clone()) else { return };
        cx.spawn(async move |this, cx| {
            // The window may still be switching chats in the same update.
            let still = this.read_with(cx, |this, _| {
                !this.running && this.ready && this.queue.chat.as_ref() == Some(&chat)
            });
            if !matches!(still, Ok(true)) {
                return;
            }
            let answer = host.call("native_take_queued", json!({ "threadId": chat })).await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(waiting) => {
                        let mut attached = this.queue.attached.remove(&chat).unwrap_or_default();
                        this.queue.drop_card(&chat);
                        if let Some(text) = waiting["text"].as_str() {
                            attached.pictures = pictures_of(&waiting);
                            this.attached = attached;
                            cx.emit(ComposerEvent::Send(text.to_string()));
                        }
                    }
                    Err(error) => this.queue.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Let a card that was taken go once it has faded. Called as the box is
    /// drawn, since every way of taking one ends there.
    pub(crate) fn retire_card(&mut self, cx: &mut Context<Self>) {
        if self.queue.leaving.is_none() || self.queue.retiring.is_some() {
            return;
        }
        if theme::get(cx).reduce_motion {
            self.queue.leaving = None;
            return;
        }
        let wait = cx.background_executor().timer(theme::motion::EXIT);
        self.queue.retiring = Some(cx.spawn(async move |this, cx| {
            wait.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.queue.leaving = None;
                this.queue.retiring = None;
                cx.notify();
            });
        }));
    }

    pub(crate) fn queued_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let chat = self.queue.chat.as_deref()?;
        let (shown, going) = match self.queue.shown(chat) {
            Some(shown) => (shown, false),
            None => {
                let (_, shown) = self.queue.leaving.as_ref().filter(|(of, _)| of == chat)?;
                (shown.clone(), true)
            }
        };
        let Shown { text, pictures, pills: chips } = shown;
        let t = theme::get(cx);
        let (color, space, radius, size) = (t.color, t.space, t.radius, t.control.xs);
        let edit = ui::icon_button("queued-edit", ui::Name::Pencil, "Edit: back to the box", size, cx)
            .on_click(cx.listener(|this, _, window, cx| this.take_back(true, window, cx)));
        let cancel = ui::icon_button("queued-cancel", ui::Name::Close, "Cancel queued message", size, cx)
            .on_click(cx.listener(|this, _, window, cx| this.take_back(false, window, cx)));
        let count = match pictures {
            0 => None,
            1 => Some("1 image".to_string()),
            n => Some(format!("{n} images")),
        };
        // What the waiting message's `/` pills attach, by their names.
        let pills = chips.into_iter().enumerate().map(|(at, title)| {
            div()
                .debug_selector(move || format!("queued-pill-{at}"))
                .flex_none()
                .max_w(space.s6 * 5.)
                .truncate()
                .px(space.s1h)
                .rounded(radius.sm)
                .bg(color.quiet)
                .child(title)
        });
        let still = t.reduce_motion;
        let card = div()
                .relative()
                .debug_selector(move || if going { "queued-card-leaving" } else { "queued-card" }.to_string())
                .flex()
                .items_center()
                .gap(space.s2)
                .w_full()
                .px(space.s3)
                .py(space.s1)
                .mb(space.s1h)
                .rounded(radius.md)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.outline)
                .bg(color.popover)
                .text_role(Role::Name, cx)
                .text_color(color.text)
                .child(ui::icon(ui::Name::Message).size(theme::icon::SM).text_color(color.text_subtle))
                .child(div().flex_none().text_color(color.text_subtle).child("Queued"))
                .children(pills)
                .children(count.map(|c| div().flex_none().text_color(color.text_muted).child(c)))
                .child(div().flex_1().min_w_0().truncate().child(text.replace('\n', " ")))
                .child(div().debug_selector(|| "queued-edit".to_string()).child(edit))
                .child(div().debug_selector(|| "queued-cancel".to_string()).child(cancel));
        if still {
            return Some(card.into_any_element());
        }
        // It fades up into place and back down, as today's does.
        let rise = space.s2;
        let (id, time) = if going {
            ("queued-leaves", theme::motion::EXIT)
        } else {
            ("queued-arrives", theme::motion::BASE)
        };
        Some(
            card.with_animation(
                id,
                Animation::new(time).with_easing(|t| theme::motion::ENTER.at(t)),
                move |card, t| {
                    let there = if going { 1.0 - t } else { t };
                    card.opacity(there).top(rise * (1.0 - there))
                },
            )
            .into_any_element(),
        )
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
