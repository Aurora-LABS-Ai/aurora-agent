//! What the person asks of a side chat: send, stop, retry, summarise, suggest
//! replies, and answer what the reply asks. `send.rs`'s, with this chat in the
//! place of the open one.

use aurora_engine_link::Attachments;
use aurora_transcript::{PromptAnswer, TranscriptEvent};
use gpui_kit::*;

use crate::{pick::to_send, wake::agents::Seat};

use super::SideChat;

impl SideChat {
    /// How this chat stands for a wake, and the model its box names.
    pub(crate) fn seat(&self, cx: &App) -> (Seat, String) {
        let composer = self.composer.read(cx);
        let model = to_send(composer.model(cx));
        let seat = Seat {
            running: self.running,
            sending: self.sending,
            writing: composer.is_writing(cx),
            model_ok: model.is_some() && self.pick.is_known() && self.why_not_send(cx).is_none(),
        };
        (seat, model.unwrap_or_default())
    }

    /// A report's turn is on its way into this chat.
    pub(crate) fn set_waking(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_sending(on, cx);
    }

    pub(super) fn send(&mut self, text: String, cx: &mut Context<Self>) {
        match text.trim() {
            "/compact" => return self.compact(cx),
            "/suggest" => return self.suggest(cx),
            _ => {}
        }
        self.error = None;
        let Some(model) = to_send(self.composer.read(cx).model(cx)) else {
            self.unsent = Some(text);
            self.fail("Not sent. The model for this chat is not known yet; send again.".into(), cx);
            return;
        };
        if let Some(why) = self.why_not_send(cx) {
            self.unsent = Some(text);
            self.fail(format!("Not sent. {why}"), cx);
            return;
        }
        let attached = self.composer.read(cx).attached();
        let new = self
            .shell
            .read(cx)
            .rail
            .find(&self.id)
            .is_some_and(|(_, chat)| chat.updated_at.is_empty());
        let attached = Attachments {
            pictures: attached.pictures,
            skill_keys: attached.skill_keys,
            rule_files: attached.rule_files,
            chips: attached.chips,
            context: attached.context,
            report: None,
            plan: new.then(|| self.composer.read(cx).plan(cx)),
            deep_research: new && self.composer.read(cx).deep_research(cx),
        };
        let (link, id, root) = (self.link.clone(), self.id.clone(), self.root.clone());
        link.set_turn_values(&id, self.composer.read(cx).turn_values(cx));
        let (shell_link, shell_id, shell_model, words) =
            (link.clone(), id.clone(), model.clone(), text.clone());
        self.shell.update(cx, |shell, cx| {
            shell.tell_open_files(&shell_link, &shell_id, cx);
            shell.ride_parked(&shell_id, cx);
            shell.turn_models.insert(shell_id.clone(), shell_model);
            shell.rail.name_draft(&shell_id, &words);
        });
        crate::send::show_at_once(&self.transcript, &id, &text, &attached, cx);
        let was_empty = std::mem::take(&mut self.empty);
        self.turn_model = Some(model.clone());
        self.set_sending(true, cx);
        cx.spawn(async move |this, cx| {
            let sent = if root.is_empty() {
                link.send_aurora(&id, &text, &model, attached).await
            } else {
                link.send_with(&root, &id, &text, &model, attached).await
            };
            let _ = this.update(cx, |this, cx| {
                match sent {
                    Ok(_) => {
                        let button = this.composer.read(cx).model(cx);
                        if let Some(keep) = this.pick.sent(&model, &button) {
                            let id = Some(this.id.clone());
                            this.composer.update(cx, |composer, cx| {
                                composer.set_chat(id, Some(keep), None, cx)
                            });
                        }
                    }
                    Err(error) => {
                        this.transcript.update(cx, |view, cx| view.unask(cx));
                        this.empty = was_empty;
                        this.unsent = Some(text);
                        this.fail(format!("Not sent. {error:#}"), cx);
                    }
                }
                this.set_sending(false, cx);
            });
        })
        .detach();
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(turn) = self.shell.read(cx).running.get(&self.id).cloned() else {
            return;
        };
        self.shell.update(cx, |shell, _| {
            shell.stopped.insert(turn.clone());
        });
        let link = self.link.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = link.stop(&turn).await {
                let _ = this.update(cx, |this, cx| {
                    this.fail(format!("The reply was not stopped. {error:#}"), cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn asked(&mut self, event: &TranscriptEvent, cx: &mut Context<Self>) {
        match event {
            TranscriptEvent::RunInBackground { tool_use_id } => {
                let (link, id) = (self.link.clone(), tool_use_id.clone());
                cx.spawn(async move |this, cx| {
                    if let Err(error) = link.run_in_background(&id).await {
                        let _ = this.update(cx, |this, cx| {
                            this.transcript.update(cx, |view, cx| view.background_failed(&id, cx));
                            this.fail(format!("The command was not moved to the background. {error:#}"), cx);
                        });
                    }
                })
                .detach();
            }
            TranscriptEvent::Waiting { chat_id, what } => {
                crate::waiting::ask(&self.composer, chat_id, what, cx)
            }
            TranscriptEvent::StopWaiting { chat_id, tool_use_id } => {
                let (chat, call) = (chat_id.clone(), tool_use_id.clone());
                self.shell.update(cx, |shell, cx| shell.stop_waiting(chat, call, cx));
            }
            TranscriptEvent::Retry { user_item_id, text, pictures, .. } => {
                let pictures = pictures.iter().map(|p| p.data.to_vec()).collect();
                self.retry(user_item_id.clone(), text.clone(), pictures, cx);
            }
            TranscriptEvent::ShowArtifact { chat_id, artifact_id, title } => {
                let tab = aurora_panels::Tab {
                    key: artifact_id.clone(),
                    title: title.clone(),
                    parent: Some(chat_id.clone()),
                    ..aurora_panels::Tab::panel(aurora_panels::Kind::Artifact)
                };
                self.shell.update(cx, |shell, cx| {
                    shell.asked_artifact = Some(tab);
                    cx.notify();
                });
            }
            _ => {}
        }
    }

    fn retry(&mut self, item: String, text: String, pictures: Vec<Vec<u8>>, cx: &mut Context<Self>) {
        if self.sending || self.running {
            return;
        }
        if let Some(why) = self.why_not_send(cx) {
            self.fail(format!("Not retried. {why}"), cx);
            return;
        }
        let (true, Some(model)) = (self.pick.is_known(), to_send(self.composer.read(cx).model(cx)))
        else {
            self.fail("Not retried. The model for this chat is not known yet.".into(), cx);
            return;
        };
        let (link, id, root) = (self.link.clone(), self.id.clone(), self.root.clone());
        let shown = self.shown.clone();
        link.set_turn_values(&id, self.composer.read(cx).turn_values(cx));
        let (shell_link, shell_id) = (link.clone(), id.clone());
        self.shell
            .update(cx, |shell, cx| shell.tell_open_files(&shell_link, &shell_id, cx));
        self.error = None;
        self.turn_model = Some(model.clone());
        self.set_sending(true, cx);
        cx.spawn(async move |this, cx| {
            let done = link
                .retry(&root, &id, &item, &text, &model, pictures, shown)
                .await;
            let now = link.open_chat(&root, &id).await;
            let _ = this.update(cx, |this, cx| {
                match now {
                    Ok(transcript) => {
                        this.show(transcript, cx);
                        if done.is_ok() {
                            this.transcript.update(cx, |view, cx| view.ask_again(cx));
                        }
                    }
                    Err(error) => this.fail(format!("That chat could not be read back. {error:#}"), cx),
                }
                if let Err(error) = done {
                    if this.composer.read(cx).text(cx).trim().is_empty() {
                        this.unsent = Some(text);
                    }
                    this.fail(format!("Not retried. {error:#}"), cx);
                }
                this.set_sending(false, cx);
            });
        })
        .detach();
    }

    /// The model and the chat, when a model may be asked.
    fn askable(&mut self, cx: &mut Context<Self>) -> Option<String> {
        if self.running || self.sending {
            self.fail("Wait for the reply to end first.".into(), cx);
            return None;
        }
        if let Some(why) = self.why_not_send(cx) {
            self.fail(why.into(), cx);
            return None;
        }
        let model = to_send(self.composer.read(cx).model(cx))?;
        self.link.set_turn_values(&self.id, self.composer.read(cx).turn_values(cx));
        Some(model)
    }

    pub(super) fn compact(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.askable(cx) else { return };
        let (link, id, root) = (self.link.clone(), self.id.clone(), self.root.clone());
        let shown = self.shown.clone();
        self.set_sending(true, cx);
        self.fail("Summarising the earlier messages…".into(), cx);
        cx.spawn(async move |this, cx| {
            let done = link.compact(&root, &id, &model, shown).await;
            let now = link.open_chat(&root, &id).await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(transcript) = now {
                    this.show(transcript, cx);
                }
                match done {
                    Ok(Some(_)) => this.error = None,
                    Ok(None) => this.fail("Nothing to summarise yet.".into(), cx),
                    Err(error) => this.fail(format!("Not summarised. {error:#}"), cx),
                }
                this.set_sending(false, cx);
            });
        })
        .detach();
    }

    pub(super) fn suggest(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.askable(cx) else { return };
        let (link, id) = (self.link.clone(), self.id.clone());
        self.composer
            .update(cx, |composer, cx| composer.suggestions_writing(&id, cx));
        let run = format!("native-side-{}", chrono::Utc::now().timestamp_millis());
        cx.spawn(async move |this, cx| {
            let replies = link.suggest(&id, &model, &run).await;
            let _ = this.update(cx, |this, cx| {
                let (replies, failed) = match replies {
                    Ok(replies) => (replies, None),
                    Err(error) => (Vec::new(), Some(error)),
                };
                this.composer
                    .update(cx, |composer, cx| composer.set_suggestions(&id, replies, cx));
                if let Some(error) = failed {
                    this.fail(format!("No suggestions. {error:#}"), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn answer(&mut self, answer: PromptAnswer, cx: &mut Context<Self>) {
        let link = self.link.clone();
        cx.spawn(async move |this, cx| {
            let (id, done) = match answer {
                PromptAnswer::Approve { tool_use_id }
                | PromptAnswer::AlwaysApprove { tool_use_id, .. } => {
                    let done = link.answer_approval(&tool_use_id, true).await;
                    (tool_use_id, done)
                }
                PromptAnswer::Reject { tool_use_id } => {
                    let done = link.answer_approval(&tool_use_id, false).await;
                    (tool_use_id, done)
                }
                PromptAnswer::Questions { tool_use_id, answers } => {
                    let done = link.answer_questions(&tool_use_id, answers).await;
                    (tool_use_id, done)
                }
            };
            if let Err(error) = done {
                let _ = this.update(cx, |this, cx| {
                    let reason = format!("{error:#}");
                    this.prompts.update(cx, |dock, cx| dock.failed(&id, reason, cx));
                });
            }
        })
        .detach();
    }
}
