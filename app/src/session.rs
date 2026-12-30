//! The window's side of the engine: start it, list its projects and chats, and
//! follow the live events. Everything that fails is shown in the window.
//! Opening a chat is in `chat_open.rs`, sending and stopping in `send.rs`.

use std::sync::Arc;
use std::time::Instant;

use aurora_chat_model::{ChatEvent, Item, Project};
use aurora_composer::Ask;
use aurora_engine_link::{EngineLink, ModelChoice};
use aurora_host::Host;
use aurora_models::{Change, Models};
use chrono::Utc;
use gpui_kit::Context;
use serde_json::{json, Value};

use crate::{
    app_log,
    archive::{sort_summaries, Marks},
    documents,
    guarded_host::Guarded,
    shell::Shell,
};

/// Where the engine is in its start-up.
pub enum Engine {
    /// `--sample`: no engine at all.
    Sample,
    Starting,
    Ready(EngineLink),
    Failed,
}

impl Engine {
    pub fn link(&self) -> Option<EngineLink> {
        match self {
            Engine::Ready(link) => Some(link.clone()),
            _ => None,
        }
    }
}

impl Shell {
    /// Start the engine off the window's thread, so the window shows first.
    pub fn connect(&mut self, cx: &mut Context<Self>) {
        let started = self.started;
        let starting = cx.background_executor().spawn(async {
            match crate::browser_tab::for_engine() {
                Some(browser) => EngineLink::start_with(Some(browser)),
                None => EngineLink::start(),
            }
        });
        cx.spawn(async move |this, cx| {
            let (link, events) = match starting.await {
                Ok(pair) => pair,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.engine = Engine::Failed;
                        this.fail(format!("The engine did not start. {error:#}"), cx);
                    });
                    return;
                }
            };
            if this
                .update(cx, |this, cx| {
                    this.report(started, "engine up");
                    this.engine = Engine::Ready(link.clone());
                    this.read_saved(cx);
                    this.follow_prompts(&link, cx);
                    this.follow_terminal_endings(&link, cx);
                    this.follow_retries(&link, cx);
                    this.follow_endings(&link, cx);
                    this.follow_agent_reports(&link, cx);
                    this.follow_retry_undone(&link, cx);
                    this.make_chips(link.clone(), cx);
                    this.follow_mcp(&link, cx);
                    this.follow_outside(&link, cx);
                    this.join_composer(link, cx);
                    this.load_projects(cx);
                    this.read_project_pins(cx);
                    this.load_model(cx);
                    this.read_starter_settings(cx);
                })
                .is_err()
            {
                return;
            }
            // Ends when the engine is dropped (the window closed).
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.on_event(event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Give the message box what it needs from the engine. The model list
    /// needs the window, so it is handed over on the next draw.
    fn join_composer(&mut self, link: EngineLink, cx: &mut Context<Self>) {
        let reading = Guarded::reading(link.clone(), self.options.log_commands);
        let host = Guarded::open(link, self.options.log_commands);
        self.transcript.update(cx, |view, cx| {
            view.offer_background(true, cx);
            view.offer_stop_waiting(true, cx);
            view.offer_retry(aurora_engine_link::retry_offered(), cx);
            view.offer_canvas(true, cx);
            view.draw_canvases(reading, cx);
        });
        self.join_box(host.clone(), cx);
        let models = Models::new(host.clone());
        log_model_warnings(&models, cx);
        // Whether Send is on depends on the list and the picked model.
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while let Ok(change) = changes.recv().await {
                let synced = this.update(cx, |this, cx| {
                    if change == Change::Selection {
                        this.stop_if_model_switched(cx);
                    }
                    this.sync_composer(cx);
                });
                if synced.is_err() {
                    break;
                }
            }
        })
        .detach();
        self.models = Some(models.clone());
        self.picker_to_join = Some((models, host));
        cx.notify();
    }

    /// What the message box needs when the engine comes up. The side may
    /// already be Aurora Chat by then, so it is said, never assumed.
    pub fn join_box(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        self.join_commands(host.clone(), cx);
        let chat_side = self.chat_surface();
        self.composer.update(cx, |composer, cx| {
            composer.accept_queued(host, cx);
            composer.accept_pictures(cx);
            // Effort, thinking and Fast go with each turn, and are kept in
            // this window's own folder.
            composer.offer_turn_values(crate::look::folder(), cx);
            composer.keep_drafts_in(crate::look::folder());
            composer.set_chat_surface(chat_side, cx);
        });
    }

    /// `/` in the message box, with `/compact` and `/suggest` run here.
    pub fn join_commands(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        let asks = cx.weak_entity();
        self.composer.update(cx, |composer, cx| {
            composer.set_commands(host, cx);
            composer.on_ask(
                move |ask, window, cx| {
                    // The box calls this while it is being updated, and the
                    // command reads the box: run it once that has ended.
                    let asks = asks.clone();
                    window.defer(cx, move |_, cx| {
                        let done = asks.update(cx, |shell, cx| match ask {
                            Ask::Compact => shell.ask_compact(cx),
                            Ask::Suggest => shell.ask_suggest(cx),
                        });
                        if let Err(error) = done {
                            app_log::warn(&format!("the command was not run: {error}"));
                        }
                    });
                },
                cx,
            );
        });
    }

    pub fn report(&self, started: Instant, step: &str) {
        if self.options.timing {
            println!("{step} after {} ms", started.elapsed().as_millis());
        }
    }

    /// `--project` shows that project only; without it, every project that has
    /// a chat.
    fn load_projects(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        if let Some(root) = self.options.project.clone() {
            self.rail.add_projects(vec![project_at(&root)]);
            self.load_chats(root, true, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let projects = link.projects().await;
            let _ = this.update(cx, |this, cx| match projects {
                Ok(mut projects) => {
                    // Keep the project left open last time even if it has no chats yet.
                    if let Some(left) = this
                        .remembered
                        .root
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
                        let want = norm(left);
                        if !projects.iter().any(|p| norm(&p.root) == want) {
                            projects.push(project_at(left));
                        }
                    }
                    let roots: Vec<String> = projects.iter().map(|p| p.root.clone()).collect();
                    this.rail.add_projects(projects);
                    // The project of the chat left open last time, else the
                    // first.
                    let start = this
                        .remembered
                        .root
                        .as_deref()
                        .map(|s| s.replace('\\', "/").trim_end_matches('/').to_lowercase())
                        .and_then(|left| {
                            roots.iter().position(|root| {
                                root.replace('\\', "/").trim_end_matches('/').to_lowercase() == left
                            })
                        })
                        .unwrap_or(0);
                    // Aurora Chat needs no project: with none, nothing
                    // below would ever read its list.
                    if roots.is_empty() && this.chat_surface() {
                        this.enter_surface(cx);
                    }
                    for (ix, root) in roots.into_iter().enumerate() {
                        this.load_chats(root, ix == start, cx);
                    }
                    cx.notify();
                }
                Err(error) => this.fail(format!("The projects could not be read. {error:#}"), cx),
            });
        })
        .detach();
    }

    /// Read a project's chats. `open_one` also opens the newest (or, with
    /// `--longest`, the biggest) once.
    pub fn load_chats(&mut self, root: String, open_one: bool, cx: &mut Context<Self>) {
        // Aurora Chat's chats have no folder.
        if root.is_empty() {
            self.load_aurora(open_one, cx);
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        let longest = self.options.longest;
        cx.spawn(async move |this, cx| {
            let chats = link.chats(&root).await;
            let marks = chat_marks(&link, Some(&root)).await;
            let biggest = if open_one && longest {
                match link.message_counts(&root).await {
                    Ok(counts) => counts.into_iter().max_by_key(|(_, count)| *count),
                    Err(error) => {
                        app_log::warn(&format!("could not count messages: {error:#}"));
                        None
                    }
                }
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| match chats {
                Ok(chats) => {
                    let first = chats.first().map(|chat| chat.id.clone());
                    for chat in &chats {
                        this.pinned.remove(&chat.id);
                    }
                    this.pinned.extend(marks.pinned);
                    this.chat_models.extend(marks.models);
                    this.rail.set_chats(&root, chats);
                    this.rail.set_archived(&root, marks.archived);
                    this.sync_title();
                    if open_one && this.chat_surface() {
                        // Aurora Chat was the side left on.
                        this.enter_surface(cx);
                    } else if open_one {
                        this.report(this.started, "chats listed");
                        let first = match &biggest {
                            Some((id, count)) => {
                                println!("longest chat has {count} messages");
                                Some(id.clone())
                            }
                            // The chat left open, or a new one if it was one.
                            None => match &this.remembered.chat {
                                Some(left) if this.rail.find(left).is_some() => Some(left.clone()),
                                None if this.remembered.root.as_deref() == Some(&root) => None,
                                _ => first,
                            },
                        };
                        match (first, this.selected.as_ref()) {
                            (Some(id), None) => this.open_chat(&id, cx),
                            // A project with no chat yet opens at home.
                            (None, None) => this.new_chat(&root, cx),
                            _ => {}
                        }
                    }
                    cx.notify();
                }
                Err(error) => this.fail(format!("The chat list could not be read. {error:#}"), cx),
            });
        })
        .detach();
    }

    /// The engine names a chat from its first message.
    pub(crate) fn sync_title(&mut self) {
        if let Some((_, chat)) = self.selected.as_ref().and_then(|id| self.rail.find(id)) {
            self.title = chat.title.clone().into();
        }
    }

    fn load_model(&mut self, cx: &mut Context<Self>) {
        let (Some(link), Some(wanted)) = (self.engine.link(), self.options.model.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let models = link.models().await;
            let _ = this.update(cx, |this, cx| {
                match models.map(|models| pick_model(&models, &wanted)) {
                    Ok(Some(model)) => {
                        this.model = Some(model);
                        this.show_pick(cx);
                    }
                    Ok(None) => this.fail(format!("No configured model matches \"{wanted}\"."), cx),
                    Err(error) => this.fail(format!("The models could not be read. {error:#}"), cx),
                }
                this.sync_composer(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Every event goes to the transcript unchanged; this only keeps the list
    /// and the message box in step.
    fn on_event(&mut self, event: ChatEvent, cx: &mut Context<Self>) {
        // Read aloud follows every chat's events and reads only the open one.
        let composer = self.composer.clone();
        let heard = self.window.update(cx, |_, window, cx| {
            composer.update(cx, |composer, cx| composer.hear(&event, window, cx));
        });
        if let Err(error) = heard {
            app_log::warn(&format!("read aloud missed an event: {error}"));
        }
        let chat_id = match &event {
            ChatEvent::TurnStarted { chat_id, turn_id, .. } => {
                self.running.insert(chat_id.clone(), turn_id.clone());
                self.unseen.remove(chat_id);
                self.rail.written(chat_id, Utc::now());
                // It has a message now: its unsent words are its own.
                self.composer
                    .update(cx, |composer, cx| composer.set_draft_key(chat_id, None, cx));
                self.hand_over_notices(chat_id, cx);
                chat_id.clone()
            }
            ChatEvent::TurnFinished { chat_id, .. } => {
                self.report(self.started, "reply ended");
                self.finished(chat_id, cx);
                chat_id.clone()
            }
            // The transcript shows the engine's words at the end of the chat.
            ChatEvent::TurnFailed { chat_id, error, .. } => {
                // A provider's error body can echo what was sent: the chat
                // shows it, the log only says how long it was.
                app_log::warn(&format!("a reply failed ({} characters in the chat)", error.len()));
                self.finished(chat_id, cx);
                chat_id.clone()
            }
            ChatEvent::ItemUpsert { chat_id, .. }
            | ChatEvent::TextDelta { chat_id, .. }
            | ChatEvent::ArgsDelta { chat_id, .. }
            | ChatEvent::OutputDelta { chat_id, .. } => chat_id.clone(),
        };
        if documents::made_a_document(&event) {
            aurora_canvas::changed(cx);
        }
        // It opens beside the chat it was made in, when that is what is shown.
        if self.page == crate::pages::Page::Home && self.selected.as_ref() == Some(&chat_id) {
            if let Some(tab) = documents::just_made(&event) {
                self.asked_artifact = Some(tab);
                cx.notify();
            }
        }
        // Review reads the saved chat, which has a changed file's lines only
        // once the turn is over.
        if let ChatEvent::ItemUpsert { item: Item::Tool { id, call, .. }, .. } = &event {
            if let Some(result) = &call.result {
                aurora_panels::review::note_edit(&chat_id, id, &call.tool, &call.args, result, cx);
            }
        }
        self.follow_turn(&chat_id, &event, cx);
        self.side_chats.hear(&event, cx);
        if self.selected.as_ref() == Some(&chat_id) {
            if let ChatEvent::ItemUpsert { item, .. } = &event {
                self.touch(item, cx);
                let id = crate::chat_open::item_id(item);
                if !self.shown.contains(&id) {
                    self.shown.push(id);
                }
                if matches!(item, aurora_chat_model::Item::User { .. }) {
                    self.show_chips(&chat_id, cx);
                }
            }
            self.transcript.update(cx, |view, cx| view.apply(&event, cx));
            if let Some(words) = self.transcript.read(cx).now_running() {
                crate::browser_tab::agent_does(&chat_id, &words, cx);
            }
        }
        self.sync_composer(cx);
        cx.notify();
    }

    fn finished(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        self.running.remove(chat_id);
        crate::browser_tab::agent_left(chat_id, cx);
        aurora_panels::review::settled(chat_id, cx);
        self.wakes
            .turn_ended
            .insert(chat_id.to_string(), Instant::now());
        if self.selected.as_deref() != Some(chat_id) {
            self.unseen.insert(chat_id.to_string());
        }
        if let Some(root) = self.rail.find(chat_id).map(|(p, _)| p.root.clone()) {
            self.load_chats(root, false, cx);
        }
    }

    /// Say what failed, over the chat that is open.
    pub fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        let chat = self.selected.clone();
        self.fail_for(chat, message, cx);
    }

    /// A failure that belongs to one chat is shown over that chat only.
    pub fn fail_for(&mut self, chat: Option<String>, message: String, cx: &mut Context<Self>) {
        app_log::warn(&message);
        self.error = Some((chat, message.into()));
        cx.notify();
    }
}

/// What the models package could not read is said once, in the log.
fn log_model_warnings(models: &Arc<Models>, cx: &mut Context<Shell>) {
    let changes = models.subscribe();
    let models = models.clone();
    cx.spawn(async move |_, _| {
        while let Ok(change) = changes.recv().await {
            if matches!(change, Change::Loaded) {
                for warning in models.read(|s| s.warnings.clone()) {
                    app_log::warn(&warning);
                }
            }
        }
    })
    .detach();
}

/// The project's pinned and archived chats, and each chat's saved model.
pub async fn chat_marks(link: &EngineLink, root: Option<&str>) -> Marks {
    // No project: Aurora Chat's own list.
    let args = match root {
        Some(root) => json!({ "workspaceRoot": root }),
        None => json!({ "surface": "chat" }),
    };
    match link
        .call("thread_list_summaries", args)
        .await
    {
        Ok(Value::Array(chats)) => sort_summaries(&chats),
        Ok(_) => Default::default(),
        Err(error) => {
            app_log::warn(&format!("could not read the pinned and archived chats: {error}"));
            Default::default()
        }
    }
}

pub fn project_at(root: &str) -> Project {
    let name = root
        .split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .unwrap_or(root);
    Project {
        root: root.to_string(),
        name: name.to_string(),
    }
}

/// The first configured model whose name or provider holds every word asked for.
fn pick_model(models: &[ModelChoice], wanted: &str) -> Option<ModelChoice> {
    let words: Vec<String> = wanted.split_whitespace().map(str::to_lowercase).collect();
    models
        .iter()
        .find(|model| {
            let all = format!("{} {} {}", model.name, model.provider, model.selection).to_lowercase();
            words.iter().all(|word| all.contains(word))
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_asked_for_must_match() {
        let model = |name: &str, provider: &str| ModelChoice {
            selection: format!("{provider}:{name}"),
            name: name.into(),
            provider: provider.into(),
            selected: false,
        };
        let models = [model("DeepSeek Flash", "DeepSeek"), model("DeepSeek Flash", "Verda")];
        assert_eq!(pick_model(&models, "flash verda").map(|m| m.provider).as_deref(), Some("Verda"));
        assert_eq!(pick_model(&models, "flash kenari"), None);
    }
}
