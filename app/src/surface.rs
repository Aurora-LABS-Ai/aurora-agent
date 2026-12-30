//! Build and Aurora Chat (`aurora-chat-surface`): switching, Aurora Chat's
//! list and new chat, and its home rows. Which side is shown is remembered in
//! the native window's own folder: his settings are not written.

use std::path::PathBuf;

use aurora_chat_model::ChatSummary;
use aurora_chat_surface::{lines, still_recent, ChatRow, Line, Surface, STARTERS};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::Utc;
use gpui_kit::{
    div, AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};

use crate::{age, app_log, archive, look, rail::Row, shell::Shell};

const FILE: &str = "native-surface.txt";
/// The name of a chat before its first message.
const NEW_CHAT: &str = "New chat";

fn file() -> Option<PathBuf> {
    look::folder().map(|folder| folder.join(FILE))
}

/// The side left on last time; today's saved one for a first run is Build.
pub fn remembered() -> Surface {
    file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(Surface::Build, |saved| Surface::saved(saved.trim()))
}

fn remember(surface: Surface) {
    if let Some(path) = file() {
        if let Err(error) = std::fs::write(path, surface.as_saved()) {
            app_log::warn(&format!("the side shown was not remembered: {error}"));
        }
    }
}

impl Shell {
    pub fn chat_surface(&self) -> bool {
        self.surface == Surface::Chat
    }

    pub fn switch_surface(&mut self, to: Surface, cx: &mut Context<Self>) {
        if to == self.surface {
            return;
        }
        crate::crash_trace::note("switch Build and Chat");
        self.left_on[self.surface as usize] = self.selected.clone();
        self.surface = to;
        // A sample run leaves nothing behind for a real one.
        if !self.options.sample {
            remember(to);
        }
        self.enter_surface(cx);
    }

    /// Put the window on the shown side: the message box, then the chat left
    /// there if it is still what the person came back for, else its home.
    pub fn enter_surface(&mut self, cx: &mut Context<Self>) {
        let chat_side = self.chat_surface();
        self.switcher
            .update(cx, |switcher, cx| switcher.set_surface(self.surface, cx));
        self.composer
            .update(cx, |composer, cx| composer.set_chat_surface(chat_side, cx));
        self.selected = None;
        self.composer_project = None;
        self.composer_chat = None;
        cx.notify();
        if chat_side {
            self.load_aurora(true, cx);
            return;
        }
        if let Some(id) = self.asked_chat.take() {
            self.open_chat(&id, cx);
            return;
        }
        let back = self.left_on[Surface::Build as usize].clone().filter(|id| {
            self.rail
                .find(id)
                .is_some_and(|(_, chat)| still_recent(&chat.updated_at, Utc::now()))
        });
        match (back, self.rail.groups.first().map(|g| g.project.root.clone())) {
            (Some(id), _) => self.open_chat(&id, cx),
            (None, Some(root)) => self.new_chat(&root, cx),
            (None, None) => {}
        }
    }

    /// "Open conversation" on a picture. Most pictures belong to Aurora Chat,
    /// whose list is read only when that side is shown.
    pub fn open_picture_chat(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        self.show_page(crate::pages::Page::Home, cx);
        let chat_side = self.rail.is_aurora(chat_id);
        match self.rail.find(chat_id) {
            // On the side that is shown: just open it.
            Some(_) if chat_side == self.chat_surface() => self.open_chat(chat_id, cx),
            found => {
                let to = if found.is_some() && !chat_side { Surface::Build } else { Surface::Chat };
                self.asked_chat = Some(chat_id.to_string());
                if to == self.surface {
                    self.load_aurora(true, cx);
                } else {
                    self.switch_surface(to, cx);
                }
            }
        }
    }

    /// Read Aurora Chat's list; with `open_one`, also go to the chat left there
    /// or to a new one.
    pub fn load_aurora(&mut self, open_one: bool, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            if open_one {
                self.new_aurora_chat(cx);
            }
            return;
        };
        cx.spawn(async move |this, cx| {
            let chats = link.aurora_chats().await;
            let marks = crate::session::chat_marks(&link, None).await;
            let _ = this.update(cx, |this, cx| {
                match chats {
                    Ok(chats) => {
                        for chat in &chats {
                            this.pinned.remove(&chat.id);
                        }
                        this.pinned.extend(marks.pinned);
                        this.chat_models.extend(marks.models);
                        this.deep.extend(marks.deep);
                        this.rail.set_aurora_chats(chats);
                        this.rail.aurora.archived = marks.archived;
                        // A renamed chat that is open.
                        this.sync_title();
                    }
                    Err(error) => this.fail(format!("The chats could not be read. {error:#}"), cx),
                }
                if open_one && this.chat_surface() {
                    let back = this.left_on[Surface::Chat as usize].clone().filter(|id| {
                        this.rail
                            .find(id)
                            .is_some_and(|(_, chat)| still_recent(&chat.updated_at, Utc::now()))
                    });
                    // At a start: the chat left open last time, however old.
                    let back = back.or_else(|| {
                        let left = this.remembered.chat.clone()?;
                        (this.selected.is_none() && this.rail.is_aurora(&left)).then_some(left)
                    });
                    // A chat asked for by name ("Open conversation") leads.
                    let asked = this.asked_chat.take();
                    if let Some(gone) = asked.as_ref().filter(|id| this.rail.find(id).is_none()) {
                        app_log::warn(&format!("the chat {gone} is not there any more"));
                        this.fail("That conversation is not there any more.".into(), cx);
                    }
                    let back = asked.filter(|id| this.rail.find(id).is_some()).or(back);
                    match back {
                        Some(id) => this.open_chat(&id, cx),
                        None => this.new_aurora_chat(cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn new_aurora_chat(&mut self, cx: &mut Context<Self>) {
        let id = self
            .engine
            .link()
            .map_or_else(|| "aurora-draft".to_string(), |link| link.new_aurora_chat());
        self.rail.add_aurora_draft(ChatSummary {
            id: id.clone(),
            title: NEW_CHAT.into(),
            updated_at: String::new(),
        });
        self.open_chat(&id, cx);
    }

    /// Aurora Chat's list in the rows the chat list draws.
    pub fn aurora_rows(&self, query: &str) -> Vec<Row> {
        let chats: Vec<ChatRow> = self
            .rail
            .aurora
            .listed()
            .map(|chat| ChatRow {
                chat: chat.clone(),
                pinned: self.pinned.contains(&chat.id),
            })
            .collect();
        let mut rows: Vec<Row> = lines(&chats, query, &self.folded)
            .into_iter()
            .map(|line| match line {
                Line::Group { id, label, open } => Row::DayGroup { id, label, open },
                Line::Note(words) => Row::Note(words),
                Line::Chat(row) => Row::Chat {
                    running: self.running.contains_key(&row.chat.id),
                    unseen: self.unseen.contains(&row.chat.id),
                    active: self.selected.as_ref() == Some(&row.chat.id),
                    age: age::compact(&row.chat.updated_at, Utc::now()),
                    pinned: row.pinned,
                    title: row.chat.title,
                    id: row.chat.id,
                },
            })
            .collect();
        let archived = self.aurora_archived(query);
        if !archived.is_empty() {
            // "No chats yet." under the list of archived ones would be wrong
            // only while searching found some of them.
            if !query.trim().is_empty() {
                rows.retain(|row| !matches!(row, Row::Note(_)));
            }
            rows.extend(archived);
        }
        rows
    }

    /// Aurora Chat's archived chats, at the bottom as Build's are.
    fn aurora_archived(&self, query: &str) -> Vec<Row> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut old: Vec<&archive::Archived> = self
            .rail
            .aurora
            .archived
            .iter()
            .filter(|old| {
                let title = old.chat.title.to_lowercase();
                words.iter().all(|word| title.contains(word))
            })
            .collect();
        if old.is_empty() {
            return Vec::new();
        }
        old.sort_by(|a, b| b.at.cmp(&a.at));
        // A search opens it, as in Build.
        let open = self.rail.archived_open || !words.is_empty();
        let mut rows = vec![Row::ArchivedHeading { count: old.len(), open }];
        if open {
            rows.extend(old.into_iter().map(|old| Row::Archived {
                id: old.chat.id.clone(),
                title: old.chat.title.clone(),
                note: archive::time_left(&old.at, Utc::now()),
                active: self.selected.as_ref() == Some(&old.chat.id),
            }));
        }
        rows
    }

    /// What a written chat was born as (deep research or not); `None` for one
    /// not written yet, whose kind the message box still chooses.
    pub fn deep_here(&self, chat_id: &str) -> Option<bool> {
        let written = self
            .rail
            .find(chat_id)
            .is_some_and(|(_, chat)| !chat.updated_at.is_empty());
        written.then(|| self.deep.contains(chat_id))
    }

    pub fn fold_day(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.folded.remove(id) {
            self.folded.insert(id);
        }
        cx.notify();
    }

    /// Aurora Chat's four opening rows; a click puts the words in the box.
    pub fn chat_starter_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let (color, space, radius, control) = (t.color, t.space, t.radius, t.control);
        STARTERS
            .iter()
            .enumerate()
            .map(|(at, starter)| {
                let prompt = starter.prompt;
                div()
                    .id(SharedString::from(format!("chat-starter-{at}")))
                    .flex()
                    .items_center()
                    .gap(space.s3)
                    .w_full()
                    .h(control.xl.height)
                    .px(space.s2h)
                    .rounded(radius.md)
                    .text_role(Role::Name, cx)
                    .text_color(color.text_muted)
                    .hover(move |s| s.bg(color.hover).text_color(color.text))
                    .on_click(cx.listener(move |this, _, window: &mut Window, cx| {
                        this.composer.update(cx, |composer, cx| {
                            composer.set_text(prompt, window, cx);
                            composer.focus(window, cx);
                        });
                    }))
                    .child(ui::icon(starter.icon).size(theme::icon::LG))
                    .child(div().flex_1().min_w_0().truncate().child(starter.title))
                    .into_any_element()
            })
            .collect()
    }
}
