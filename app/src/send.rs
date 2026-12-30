//! Sending a message, stopping a reply, and whether Send is on. The model
//! rules are in `pick.rs`.

use aurora_engine_link::{Attachments, EngineLink};
use aurora_host::Host as _;
use aurora_transcript::{Chip, TranscriptView};
use gpui_kit::{App, Context, Entity};

use crate::{
    guarded_host::Guarded,
    pages::Page,
    pick::{to_send, Ready},
    sample,
    session::Engine,
    shell::Shell,
};

/// Show a message in its chat before the engine has taken it.
pub(crate) fn show_at_once(
    transcript: &Entity<TranscriptView>,
    chat: &str,
    text: &str,
    attached: &Attachments,
    cx: &mut App,
) {
    let pills = attached.pills_at_once().into_iter().map(|pill| Chip {
        kind: pill.kind,
        title: pill.title,
        marker: pill.marker,
        hint: pill.hint,
    });
    let (pills, pictures) = (pills.collect(), attached.pictures_at_once());
    transcript.update(cx, |view, cx| view.ask(chat, text.to_string(), pictures, pills, cx));
}

impl Shell {
    pub fn send(&mut self, text: String, cx: &mut Context<Self>) {
        // Today these two are commands, never words for the model.
        match text.trim() {
            "/compact" => return self.ask_compact(cx),
            "/suggest" => return self.ask_suggest(cx),
            _ => {}
        }
        self.send_message(text, cx);
    }

    /// A Retry whose reply then failed: the chat is read again, since the
    /// earlier answer may be back, and the reason is said.
    pub fn follow_retry_undone(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let events = link.events(aurora_engine_link::RETRY_UNDONE);
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let word = |key: &str| event[key].as_str().unwrap_or_default().to_string();
                let (chat, error) = (word("chatId"), word("error"));
                let Ok(found) = this.update(cx, |this, _| {
                    this.engine.link().zip(this.rail.find(&chat).map(|(p, _)| p.root.clone()))
                }) else {
                    break;
                };
                let Some((link, root)) = found else {
                    continue;
                };
                let now = link.open_chat(&root, &chat).await;
                let told = this.update(cx, |this, cx| {
                    if this.selected.as_ref() == Some(&chat) {
                        if let Ok(transcript) = now {
                            this.show(transcript, cx);
                        }
                    }
                    this.fail_for(Some(chat.clone()), format!("Not retried. {error}"), cx);
                });
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// "Retry" on a message of the person's: cut the chat back to just before
    /// it (the engine link finds the saved message itself and refuses if it
    /// cannot) and send it again. Nothing is cut unless it could be sent.
    pub fn retry(&mut self, chat: String, item: String, text: String, pictures: Vec<Vec<u8>>, cx: &mut Context<Self>) {
        crate::crash_trace::note("retry");
        if self.selected.as_ref() != Some(&chat) || self.sending || self.running.contains_key(&chat) {
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        if let Some(why) = self.why_not_send(cx) {
            self.fail(format!("Not retried. {why}"), cx);
            return;
        }
        if !self.pick.is_known() {
            self.fail("Not retried. The model for this chat is not known yet.".into(), cx);
            return;
        }
        let Some(root) = self.rail.find(&chat).map(|(p, _)| p.root.clone()) else {
            return;
        };
        let Some(model) = to_send(self.composer.read(cx).model(cx)) else {
            return;
        };
        self.sending = true;
        self.turn_models.insert(chat.clone(), model.clone());
        self.sync_composer(cx);
        let shown = self.shown.clone();
        link.set_turn_values(&chat, self.composer.read(cx).turn_values(cx));
        self.tell_open_files(&link, &chat, cx);
        cx.spawn(async move |this, cx| {
            // The link keeps a copy of the chat and puts it back unless the
            // message is saved again.
            let done = link
                .retry(&root, &chat, &item, &text, &model, pictures, shown)
                .await;
            let now = link.open_chat(&root, &chat).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                if this.selected.as_ref() == Some(&chat) {
                    match now {
                        Ok(transcript) => {
                            this.show(transcript, cx);
                            if done.is_ok() {
                                this.transcript.update(cx, |view, cx| view.ask_again(cx));
                            }
                        }
                        Err(error) => this.fail_for(
                            Some(chat.clone()),
                            format!("That chat could not be read back. {error:#}"),
                            cx,
                        ),
                    }
                }
                if let Err(error) = done {
                    // The words go back to that chat's box, unless something
                    // else is being typed there; nothing was lost.
                    if this.composer.read(cx).text(cx).trim().is_empty() {
                        this.unsent = Some((chat.clone(), text));
                    }
                    this.fail_for(Some(chat), format!("Not retried. {error:#}"), cx);
                }
                this.sync_composer(cx);
            });
        })
        .detach();
    }

    fn send_message(&mut self, text: String, cx: &mut Context<Self>) {
        crate::crash_trace::note("send");
        let Some(chat_id) = self.selected.clone() else {
            return;
        };
        // Another chat's failure stays until its chat is sent to again.
        if self.error.as_ref().is_some_and(|(chat, _)| chat.as_ref() == Some(&chat_id)) {
            self.error = None;
        }
        if matches!(self.engine, Engine::Sample) {
            let mut transcript = sample::transcript(&chat_id, &self.title);
            transcript.items.push(sample::said("sent", &text));
            self.show(transcript, cx);
            self.running.insert(chat_id, "sample".into());
            self.sync_composer(cx);
            return;
        }
        let Some(root) = self.rail.find(&chat_id).map(|(p, _)| p.root.clone()) else {
            return;
        };
        let Some(link) = self.engine.link() else {
            return;
        };
        let Some(model) = to_send(self.composer.read(cx).model(cx)) else {
            self.unsent = Some((chat_id, text));
            self.fail("Not sent. The model for this chat is not known yet; send again.".into(), cx);
            return;
        };
        if let Some(why) = self.why_not_send(cx) {
            self.unsent = Some((chat_id, text));
            self.fail(format!("Not sent. {why}"), cx);
            return;
        }
        // What the pills and picture cards stand for goes with the words.
        let attached = self.composer.read(cx).attached();
        let new = self
            .rail
            .find(&chat_id)
            .is_some_and(|(_, chat)| chat.updated_at.is_empty());
        // Aurora Chat only, and only the chat's first message.
        let deep = new && root.is_empty() && self.composer.read(cx).deep_research(cx);
        let attached = Attachments {
            pictures: attached.pictures,
            skill_keys: attached.skill_keys,
            rule_files: attached.rule_files,
            chips: attached.chips,
            context: attached.context,
            report: None,
            plan: new.then(|| self.composer.read(cx).plan(cx)),
            deep_research: deep,
        };
        link.set_turn_values(&chat_id, self.composer.read(cx).turn_values(cx));
        self.tell_open_files(&link, &chat_id, cx);
        self.ride_parked(&chat_id, cx);
        self.sending = true;
        self.turn_models.insert(chat_id.clone(), model.clone());
        if let Some(name) = self.rail.name_draft(&chat_id, &text) {
            self.title = name.into();
        }
        // In the chat now, not once the engine has read everything it needs.
        show_at_once(&self.transcript, &chat_id, &text, &attached, cx);
        self.sync_composer(cx);
        cx.spawn(async move |this, cx| {
            // The title maker names a new chat from these words.
            let first = new.then(|| text.clone());
            // No folder: Aurora Chat, with its own tools.
            let sent = if root.is_empty() {
                link.send_aurora(&chat_id, &text, &model, attached).await
            } else {
                link.send_with(&root, &chat_id, &text, &model, attached).await
            };
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                if let Some(words) = first.filter(|_| sent.is_ok()) {
                    this.make_title(chat_id.clone(), Some(words), cx);
                }
                // The first message of an Aurora Chat fixes its kind.
                if sent.is_ok() && new && root.is_empty() {
                    if deep {
                        this.deep.insert(chat_id.clone());
                    }
                    if this.selected.as_ref() == Some(&chat_id) {
                        this.composer
                            .update(cx, |composer, cx| composer.set_deep_here(Some(deep), cx));
                    }
                }
                match sent {
                    Ok(_) if this.selected.as_ref() == Some(&chat_id) => {
                        let button = this.composer.read(cx).model(cx);
                        if let Some(keep) = this.pick.sent(&model, &button) {
                            // No mode: Agent or Plan stays as the button has it.
                            let id = Some(chat_id.clone());
                            this.composer.update(cx, |composer, cx| {
                                composer.set_chat(id, Some(keep), None, cx)
                            });
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        // What was typed goes back in the box beside the reason.
                        if this.selected.as_ref() == Some(&chat_id) {
                            this.transcript.update(cx, |view, cx| view.unask(cx));
                        }
                        this.unsent = Some((chat_id.clone(), text));
                        this.fail_for(Some(chat_id), format!("Not sent. {error:#}"), cx);
                    }
                }
                this.sync_composer(cx);
            });
        })
        .detach();
    }

    /// As today: picking another model while the open chat's reply runs ends
    /// that reply, so the button never names a model other than the one at
    /// work.
    pub fn stop_if_model_switched(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.selected.clone() else {
            return;
        };
        if !self.running.contains_key(&chat) || !self.pick.is_known() {
            return;
        }
        let button = self.composer.read(cx).model(cx);
        if button.is_empty() || self.turn_models.get(&chat).is_none_or(|sent| *sent == button) {
            return;
        }
        self.turn_models.remove(&chat);
        self.stop(cx);
        self.fail_for(Some(chat), "The reply was stopped: the model was changed.".into(), cx);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        crate::crash_trace::note("stop");
        let Some(chat_id) = self.selected.clone() else {
            return;
        };
        if matches!(self.engine, Engine::Sample) {
            self.running.remove(&chat_id);
            self.sync_composer(cx);
            return;
        }
        let (Some(link), Some(turn_id)) = (self.engine.link(), self.running.get(&chat_id).cloned())
        else {
            return;
        };
        self.stopped.insert(turn_id.clone());
        cx.spawn(async move |this, cx| {
            if let Err(error) = link.stop(&turn_id).await {
                let _ = this.update(cx, |this, cx| {
                    this.fail(format!("The reply was not stopped. {error:#}"), cx)
                });
            }
        })
        .detach();
    }

    pub fn sync_composer(&mut self, cx: &mut Context<Self>) {
        let running = self
            .selected
            .as_ref()
            .is_some_and(|id| self.running.contains_key(id));
        let sample = matches!(self.engine, Engine::Sample);
        let ready = Ready {
            connected: sample || self.engine.link().is_some(),
            // A model asked for on the command line must be found first.
            asked_found: self.options.model.is_none() || self.model.is_some() || sample,
            // Until the chat's saved model is read, the button may still show
            // the selected one.
            pick_known: self.pick.is_known() || sample,
            sending: self.sending,
            chat_open: self.selected.is_some(),
            model_ok: sample || self.why_not_send(cx).is_none(),
        }
        .can_send();
        let home = self.at_home();
        self.composer.update(cx, |composer, cx| {
            composer.set_state(ready, running, cx);
            composer.set_home(home, cx);
        });
        self.follow_project_in_composer(cx);
        // A file link in a reply must lie inside this folder.
        aurora_ui::set_link_project(cx, self.project_root().map(Into::into));
        aurora_canvas::set_chat(self.selected.clone(), cx);
        aurora_canvas::set_project(self.project_root(), cx);
        let mut turns: Vec<String> = self.running.keys().cloned().collect();
        turns.sort();
        aurora_canvas::set_running(turns, cx);
        self.sync_chips(cx);
    }

    /// Why the model on the button cannot be sent with. `None` until the list
    /// and the chat's own model are read: nothing to say yet, and Send waits
    /// on those two anyway.
    pub fn why_not_send(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        let models = self.models.as_ref()?;
        if self.selected.is_none() || !self.pick.is_known() {
            return None;
        }
        let button = self.composer.read(cx).model(cx);
        models.read(|s| s.loaded.then(|| s.send_problem(&button)).flatten())
    }

    /// On another chat the message box reads its models again: Settings' model
    /// may have changed, and what failed for the last chat is not this one's.
    pub fn follow_chat_in_composer(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        // Back from Settings: the box's switches may have changed there.
        let home = self.page == Page::Home;
        if std::mem::replace(&mut self.away_from_home, !home) && home {
            self.composer
                .update(cx, |composer, cx| composer.read_refine(cx));
            self.read_starter_settings(cx);
        }
        self.follow_starters(cx);
        if self.models.is_none() || self.composer_chat == self.selected {
            return;
        }
        self.composer_chat = self.selected.clone();
        self.composer
            .update(cx, |composer, cx| composer.reload_models(window, cx));
    }

    /// `@` in the message box searches the open chat's project.
    fn follow_project_in_composer(&mut self, cx: &mut Context<Self>) {
        let root = self.project_root();
        if root == self.composer_project {
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        self.composer_project = root.clone();
        let host = Guarded::open(link, self.options.log_commands);
        self.composer
            .update(cx, |composer, cx| composer.set_project(host, root, cx));
    }

    /// "Run in background" on a running command's row.
    pub fn run_in_background(&mut self, tool_use_id: String, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Err(error) = link.run_in_background(&tool_use_id).await {
                let _ = this.update(cx, |this, cx| {
                    this.transcript
                        .update(cx, |view, cx| view.background_failed(&tool_use_id, cx));
                    this.fail(format!("The command was not moved to the background. {error:#}"), cx);
                });
            }
        })
        .detach();
    }
}
