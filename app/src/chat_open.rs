//! Opening a chat, making a new one and adding a project.

use std::time::Instant;

use aurora_chat_model::{ChatSummary, Item, Transcript};
use gpui_kit::{Context, PathPromptOptions, Window};
use serde_json::json;

use crate::{
    guarded_host::Guarded,
    pages::Page,
    sample,
    session::{project_at, Engine},
    shell::Shell,
};

/// The title of a chat before its first reply names it.
pub const NEW_CHAT: &str = "New chat";

impl Shell {
    pub fn open_chat(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        crate::crash_trace::note("open chat");
        let Some((project, chat)) = self.rail.find(chat_id) else {
            return;
        };
        let (root, chat) = (project.root.clone(), chat.clone());
        self.leave_rename(cx);
        self.show_page(Page::Home, cx);
        self.selected = Some(chat.id.clone());
        self.unseen.remove(&chat.id);
        self.title = chat.title.clone().into();
        self.opening += 1;
        let ticket = self.opening;
        self.pick.forget();
        let deep = self.deep_here(&chat.id);
        // A new chat's words belong to its project until it has a message.
        let place = chat.updated_at.is_empty().then(|| format!("new:{root}"));
        self.composer.update(cx, |composer, cx| {
            composer.set_deep_here(deep, cx);
            composer.set_draft_key(&chat.id, place, cx);
        });
        self.prompts
            .update(cx, |dock, cx| dock.set_chat(Some(&chat.id), cx));
        self.sync_composer(cx);
        cx.notify();

        if matches!(self.engine, Engine::Sample) {
            let draft = chat.updated_at.is_empty();
            let shown = if draft {
                empty(&chat.id)
            } else {
                sample::transcript(&chat.id, &chat.title)
            };
            self.show(shown, cx);
            self.sync_composer(cx);
            return;
        }
        // Clear the old chat at once, so it is never shown under the new title.
        self.show(empty(&chat.id), cx);
        // The message box follows at once; the saved model and mode arrive
        // with the chat.
        if let Some(link) = self.engine.link() {
            let host = Guarded::open(link, self.options.log_commands);
            let (project, id) = (root.clone(), chat.id.clone());
            self.composer.update(cx, |composer, cx| {
                composer.set_project(host, Some(project).filter(|p| !p.is_empty()), cx);
                composer.set_chat(Some(id), None, None, cx);
            });
        }
        // Read for a draft too: a model may already have been picked for it.
        // Nothing can be sent until this has answered.
        self.read_saved_pick(chat.id.clone(), ticket, cx);
        // A chat not yet written has nothing else to read.
        if chat.updated_at.is_empty() {
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        let asked = Instant::now();
        cx.spawn(async move |this, cx| {
            let opened = link.open_chat(&root, &chat.id).await;
            let _ = this.update(cx, |this, cx| {
                // Another chat was picked while this one was being read.
                if this.opening != ticket {
                    return;
                }
                match opened {
                    Ok(transcript) => {
                        if this.options.timing {
                            println!(
                                "chat of {} items read in {} ms",
                                transcript.items.len(),
                                asked.elapsed().as_millis()
                            );
                        }
                        this.title = transcript.title.clone().into();
                        this.show(transcript, cx);
                    }
                    Err(error) => this.fail(format!("That chat could not be opened. {error:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The model and the Agent / Plan mode saved on a chat.
    fn read_saved_pick(&mut self, id: String, ticket: u64, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::open(link, self.options.log_commands);
        cx.spawn(async move |this, cx| {
            let saved = host.call("thread_load", json!({ "threadId": id })).await;
            let _ = this.update(cx, |this, cx| {
                if this.opening != ticket {
                    return;
                }
                match saved {
                    Ok(saved) => {
                        // A chat not written yet holds its pick here.
                        let model = saved["model"].as_str().map(str::to_string).or_else(|| {
                            this.models.as_ref().and_then(|models| models.draft_model(&id))
                        });
                        let plan = saved["execution_mode"].as_str().map(|mode| mode == "plan");
                        this.pick.read(model, plan);
                        this.show_pick(cx);
                        this.sync_composer(cx);
                    }
                    Err(error) => {
                        this.fail(format!("The chat's model could not be read. {error}"), cx)
                    }
                }
            });
        })
        .detach();
    }

    /// Put the open chat's model on the message box.
    pub fn show_pick(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let asked = self.model.as_ref().map(|m| m.selection.as_str());
        let (model, plan) = self.pick.show(asked);
        self.composer
            .update(cx, |composer, cx| composer.set_chat(Some(id), model, plan, cx));
    }

    /// The `/` chips saved with this chat's messages, onto the chat on screen.
    pub fn show_chips(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let chips = link
            .chips_of(chat_id)
            .into_iter()
            .map(|(item, chips)| {
                let chips = chips
                    .into_iter()
                    .map(|pill| aurora_transcript::Chip {
                        kind: pill.kind,
                        title: pill.title,
                        marker: pill.marker,
                        hint: pill.hint,
                    })
                    .collect();
                (item, chips)
            })
            .collect();
        self.transcript.update(cx, |view, cx| view.set_chips(chips, cx));
    }

    pub fn show(&mut self, transcript: Transcript, cx: &mut Context<Self>) {
        // What is on screen, for Retry to hold the saved chat against.
        self.shown = transcript.items.iter().map(item_id).collect();
        self.chat_files = crate::at_files::touched(transcript.items.iter());
        self.tell_chat_files(cx);
        self.show_chips(&transcript.chat_id, cx);
        // Left mid-reply, or waiting for an approval: it is still at work.
        let running = self
            .selected
            .as_ref()
            .is_some_and(|chat| self.running.contains_key(chat));
        self.transcript.update(cx, |view, cx| {
            view.show(transcript, cx);
            view.set_running(running, cx);
        });
    }

    pub fn new_chat(&mut self, root: &str, cx: &mut Context<Self>) {
        crate::crash_trace::note("new chat");
        if self.chat_surface() || root.is_empty() {
            self.new_aurora_chat(cx);
            return;
        }
        if matches!(self.engine, Engine::Sample) {
            self.open_draft(root, "draft".into(), cx);
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        let root = root.to_string();
        cx.spawn(async move |this, cx| {
            let id = link.new_chat(&root).await;
            let _ = this.update(cx, |this, cx| match id {
                Ok(id) => this.open_draft(&root, id, cx),
                Err(error) => this.fail(format!("A new chat could not be made. {error:#}"), cx),
            });
        })
        .detach();
    }

    /// A chat that is not written yet: the home screen, until its first message.
    fn open_draft(&mut self, root: &str, id: String, cx: &mut Context<Self>) {
        self.rail.add_draft(
            root,
            ChatSummary {
                id: id.clone(),
                title: NEW_CHAT.into(),
                updated_at: String::new(),
            },
        );
        self.open_chat(&id, cx);
    }

    /// List a folder as a project and start a chat in it.
    pub fn open_folder(&mut self, root: String, cx: &mut Context<Self>) {
        self.rail.add_projects(vec![project_at(&root)]);
        self.load_chats(root.clone(), false, cx);
        self.new_chat(&root, cx);
    }

    /// Pick a folder and list it as a project.
    pub fn add_project(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("add project");
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add project".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(picked) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Some(paths)) => {
                    for path in paths {
                        this.open_folder(path.to_string_lossy().into_owned(), cx);
                    }
                }
                Ok(None) => {}
                Err(error) => this.fail(format!("The folder picker failed. {error:#}"), cx),
            });
        })
        .detach();
    }
}

pub fn item_id(item: &Item) -> String {
    match item {
        Item::User { id, .. }
        | Item::Assistant { id, .. }
        | Item::Thinking { id, .. }
        | Item::Tool { id, .. }
        | Item::Event { id, .. }
        | Item::Request { id, .. } => id.clone(),
    }
}

fn empty(chat_id: &str) -> Transcript {
    Transcript {
        chat_id: chat_id.into(),
        title: NEW_CHAT.into(),
        items: Vec::new(),
    }
}
