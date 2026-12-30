//! The open chat's checklist: a chip that counts closed tasks and a card with
//! the list. Rust owns the list; this shows what it sends.
use aurora_theme::{Role, TextRole};
use super::popup::{popup, HasPopup, Popup};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    content: String,
    #[serde(default)]
    active_form: Option<String>,
    status: Status,
}

impl Item {
    /// Present-continuous wording while it is the one being worked on.
    fn words(&self) -> &str {
        match (&self.status, &self.active_form) {
            (Status::InProgress, Some(active)) if !active.is_empty() => active,
            _ => &self.content,
        }
    }
}

fn parse(payload: &Value) -> Vec<Item> {
    payload
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect()
}

pub struct Checklist {
    host: Arc<dyn Host>,
    chat: Option<String>,
    streaming: bool,
    lists: HashMap<String, Vec<Item>>,
    /// Closed by the person; the next write shows it again.
    dismissed: HashSet<String>,
    error: Option<String>,
    popup: Popup,
    scroll: ScrollHandle,
    /// The open card has been moved to the step being done.
    placed: bool,
    _listen: Task<()>,
    read: Option<Task<()>>,
}

impl HasPopup for Checklist {
    fn popup(&mut self) -> &mut Popup {
        &mut self.popup
    }

    fn shown(&mut self, _: &mut Context<Self>) {
        if !self.popup.open() {
            self.placed = false;
        }
    }
}

impl Checklist {
    pub fn new(host: Arc<dyn Host>, cx: &mut Context<Self>) -> Self {
        let writes = host.events("agent_todo_write");
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(event) = writes.recv().await {
                if this
                    .update(cx, |this, cx| this.written(&event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            host,
            chat: None,
            streaming: false,
            lists: HashMap::new(),
            dismissed: HashSet::new(),
            error: None,
            popup: Popup::new(cx),
            scroll: ScrollHandle::new(),
            placed: false,
            _listen: listen,
            read: None,
        }
    }

    /// Pin the card open, as a click on the chip does.
    pub fn open_card(&mut self, cx: &mut Context<Self>) {
        self.popup.pin();
        cx.notify();
    }

    /// The open chat, and whether its turn is running. Cheap to call on every
    /// change.
    pub fn set_chat(&mut self, chat: Option<String>, streaming: bool, cx: &mut Context<Self>) {
        if self.streaming != streaming {
            self.streaming = streaming;
            cx.notify();
        }
        if self.chat == chat {
            return;
        }
        self.chat = chat;
        self.popup.close();
        self.error = None;
        self.read = None;
        cx.notify();
        let Some(chat) = self.chat.clone() else {
            return;
        };
        // A list an event already brought is at least as new as the file.
        if self.lists.contains_key(&chat) || self.dismissed.contains(&chat) {
            return;
        }
        let host = self.host.clone();
        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("todo_list_for_thread", json!({ "threadId": chat }))
                .await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(payload) => {
                        this.lists.entry(chat).or_insert_with(|| parse(&payload));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    fn written(&mut self, event: &Value, cx: &mut Context<Self>) {
        let Some(chat) = event["threadId"].as_str().filter(|c| !c.is_empty()) else {
            return;
        };
        let items = parse(&event["todos"]);
        self.dismissed.remove(chat);
        let open = self.chat.as_deref() == Some(chat);
        let flash = open && !items.is_empty();
        self.lists.insert(chat.to_owned(), items);
        if open {
            self.error = None;
        }
        if flash {
            self.popup.flash(cx);
        }
        cx.notify();
    }

    fn items(&self) -> Option<&[Item]> {
        let chat = self.chat.as_deref()?;
        if self.dismissed.contains(chat) {
            return None;
        }
        self.lists
            .get(chat)
            .map(Vec::as_slice)
            .filter(|items| !items.is_empty())
    }

    /// `(closed, total)`: cancelled counts as closed. `None` draws nothing.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let items = self.items()?;
        let closed = items
            .iter()
            .filter(|i| matches!(i.status, Status::Completed | Status::Cancelled))
            .count();
        Some((closed, items.len()))
    }

    pub fn running(&self) -> bool {
        self.streaming
            && self
                .items()
                .is_some_and(|items| items.iter().any(|i| i.status == Status::InProgress))
    }

    /// A task left open by a turn that ended is held, not busy.
    fn held(&self) -> Option<&Item> {
        if self.streaming {
            return None;
        }
        self.items()?
            .iter()
            .find(|i| i.status == Status::InProgress)
    }

    /// The chip's name, for its tooltip.
    pub fn title(&self) -> Option<String> {
        let (closed, total) = self.progress()?;
        let items = self.items()?;
        let active = items.iter().find(|i| i.status == Status::InProgress);
        Some(match (self.held(), active) {
            (Some(held), _) => format!("Paused — {}, {closed} of {total} done", held.content),
            _ if closed == total => format!("Tasks complete — {closed} of {total}"),
            (None, Some(active)) => format!("{} — {closed} of {total} done", active.words()),
            _ => format!("Tasks — {closed} of {total} done"),
        })
    }

    fn mark(&self, status: Status, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let size = theme::icon::MD;
        let slot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size);
        match status {
            Status::Completed => slot
                .text_color(c.added)
                .child(ui::icon(ui::Name::Check).size(size)),
            Status::Cancelled => slot
                .text_color(c.text_subtle)
                .child(ui::icon(ui::Name::Close).size(size)),
            Status::InProgress if self.streaming => {
                slot.child(Spinner::new().xsmall().color(c.accent))
            }
            Status::InProgress => slot
                .text_color(c.text_subtle)
                .child(ui::icon(ui::Name::Pause).size(size)),
            Status::Pending => slot.child(
                div()
                    .size(t.space.s2)
                    .rounded(t.radius.pill)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(c.text_subtle),
            ),
        }
        .into_any_element()
    }

    fn card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let (closed, total) = self.progress().unwrap_or_default();
        let items = self.items().map(<[Item]>::to_vec).unwrap_or_default();
        // A long list opens at the step being done, not at step 1. (Today's
        // card opens at the top; this is better.)
        if !self.placed {
            if let Some(at) = items.iter().position(|i| i.status == Status::InProgress) {
                self.scroll.scroll_to_item(at);
            }
            self.placed = true;
        }
        let heading = match (
            self.held(),
            items.iter().find(|i| i.status == Status::InProgress),
        ) {
            (Some(held), _) => format!("Paused — {}", held.content),
            _ if closed == total => "Tasks complete".into(),
            (None, Some(active)) => active.words().to_owned(),
            _ => "Tasks".into(),
        };
        let rows = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let state = match item.status {
                    Status::Pending => "Not started",
                    Status::InProgress if self.streaming => "In progress",
                    Status::InProgress => "Paused",
                    Status::Completed => "Done",
                    Status::Cancelled => "Cancelled",
                };
                let done = matches!(item.status, Status::Completed | Status::Cancelled);
                div()
                    .id(("task", i))
                    .flex()
                    .items_start()
                    .gap(t.space.s2)
                    .px(t.space.s3)
                    .py(t.space.s1)
                    .tooltip(ui::tooltip(state))
                    .child(div().pt(t.space.half).child(self.mark(item.status, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(if done { c.text_muted } else { c.text })
                            .child(item.words().to_owned()),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .py(t.space.s2)
            .gap(t.space.s1)
            .text_role(Role::Name, cx)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .px(t.space.s3)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_role(Role::Strong, cx)
                            .debug_selector(|| "tasks-heading".into())
                            .truncate()
                            .child(heading.split_whitespace().collect::<Vec<_>>().join(" ")),
                    )
                    .child(
                        div()
                            .debug_selector(|| "tasks-count".into())
                            .flex_none()
                            .whitespace_nowrap()
                            .text_color(c.text_muted)
                            .child(format!("{closed}/{total}")),
                    )
                    .child(
                        ui::icon_button(
                            "tasks-dismiss",
                            ui::Name::Close,
                            "Dismiss tasks",
                            t.control.xs,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.chat.clone() {
                                this.dismissed.insert(chat);
                            }
                            this.popup.close();
                            cx.notify();
                        })),
                    ),
            )
            .child(div().px(t.space.s3).flex_none().child(ui::progress(
                "tasks-progress",
                "Tasks done",
                closed as f32 / total.max(1) as f32,
                cx,
            )))
            .child(crate::fit(
                "task-rows-bar",
                div()
                    .id("task-rows")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
                &self.scroll,
            ))
            .into_any_element()
    }
}

impl Render for Checklist {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((closed, total)) = self.progress() else {
            // A list that could not be read says why; no list shows nothing.
            return match &self.error {
                Some(error) => {
                    ui::inline_error(format!("Could not read the checklist: {error}"), cx)
                        .into_any_element()
                }
                None => div().into_any_element(),
            };
        };
        let t = theme::get(cx);
        let glyph = if self.running() {
            Spinner::new()
                .xsmall()
                .color(t.color.accent)
                .into_any_element()
        } else {
            ui::icon(ui::Name::Checklist)
                .size(theme::icon::MD)
                .into_any_element()
        };
        let chip = ui::button("tasks-chip", "", ui::ButtonKind::Ghost, cx).child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s1h)
                .text_role(Role::Name, cx)
                .child(glyph)
                .child(format!("{closed}/{total}")),
        );
        let tip = self.title().unwrap_or_default();
        popup(self, "tasks-popup", chip, tip, Self::card, false, true, cx)
    }
}
