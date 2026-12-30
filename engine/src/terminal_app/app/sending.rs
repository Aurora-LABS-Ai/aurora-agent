//! Sending a message to the engine and taking in what it says back: a new
//! turn, words for the running one, the turn's events, its end and Stop.

use crate::terminal_app::composer::Composer;
use crate::terminal_app::data::Mode;
use crate::terminal_app::engine::{FromEngine, Send, Starting};
use crate::terminal_app::transcript::{Outcome, Turn, TurnState};

use super::{App, Focus, Screen, Window};

impl App {
    // ── Sending ──────────────────────────────────────────────────────────────

    /// Hand a sent message to the engine. Enter took it out of the box as it
    /// was at that moment ([`App::outbox`]); if it cannot be handed over it
    /// goes back into the box, so nothing typed is lost. A message sent
    /// before the engine is up waits for it; one sent while Aurora works
    /// joins the running turn.
    pub fn deliver(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        if self.link.is_none() {
            // A start that failed is tried again for this message.
            self.start_engine();
            self.say("Starting Aurora… your message goes as soon as it is ready.");
            return;
        }
        let Some(sent) = self.outbox.take() else { return };
        if self.running().is_some() {
            self.add_to_running_turn(sent);
            return;
        }
        self.send(sent.message(), sent.text().trim().to_string(), sent.images().len(), None);
    }

    /// Start a turn with `message`; `shown` is what the transcript says the
    /// user wrote. `process_report`: the turn is started by a background
    /// command ending ([`super::background`]), and this is its one line.
    pub(super) fn send(&mut self, message: String, shown: String, pictures: usize, process_report: Option<String>) {
        let Some(link) = &self.link else { return };
        let thread_id = self.thread_id.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone();
        let turn_id = uuid::Uuid::new_v4().to_string();
        let mode = match self.mode {
            Mode::Agent => crate::agent_runtime::ipc::AgentExecutionMode::Agent,
            Mode::Plan => crate::agent_runtime::ipc::AgentExecutionMode::Plan,
        };
        link.send(Send {
            thread_id: thread_id.clone(),
            turn_id: turn_id.clone(),
            message,
            mode,
            workspace: self.data.path.clone(),
            model: self.picked_model.clone(),
            process_report,
        });
        // Endings that were waiting for this chat's next turn go into it.
        self.reports_ride_along(&thread_id);
        // The name the engine gives a new chat from its first message.
        if self.title.is_none() {
            self.title = Some(crate::agent_runtime::title::derive_thread_title(&shown)).filter(|title| !title.is_empty());
        }
        self.turns.push(Turn::new(&turn_id, &shown, pictures));
        self.card_scroll = 0;
        self.screen = Screen::Chat;
        self.focus = Focus::Composer;
        self.highlight = None;
        self.scroll = 0;
    }

    /// Enter while Aurora works: the words go into the running turn, read
    /// after its current step (the window's "send while it works"). What
    /// cannot go that way comes back into the box.
    fn add_to_running_turn(&mut self, sent: Composer) {
        if !sent.images().is_empty() {
            self.composer.put_back(sent);
            self.say("A picture cannot join a running turn. Send it when Aurora finishes, or press Esc to stop first.");
            return;
        }
        let text = sent.text().trim().to_string();
        let queued = match (&self.link, &self.thread_id) {
            (Some(link), Some(thread_id)) => link.queue(thread_id, text.clone()),
            _ => Err("this chat has no running turn to add it to".to_string()),
        };
        match queued {
            // Words already waiting are joined by the engine; show both.
            Ok(()) => {
                self.waiting = Some(match self.waiting.take() {
                    Some(earlier) => format!("{earlier}\n{text}"),
                    None => text,
                });
            }
            Err(error) => {
                self.composer.put_back(sent);
                self.say(format!("Could not add that to the running turn: {error}"));
            }
        }
    }

    /// The engine coming up (then a waiting message goes), and everything it
    /// said since the last frame.
    pub fn pump(&mut self) {
        if let Some(result) = self.starting.as_mut().and_then(Starting::poll) {
            self.starting = None;
            match result {
                Ok(link) => {
                    self.link = Some(link);
                    if self.outbox.is_some() {
                        // The "starting" line has done its job.
                        self.notice = None;
                        self.deliver();
                    }
                }
                Err(error) => {
                    // The message goes back into the box; sending it again
                    // tries the start again.
                    if let Some(sent) = self.outbox.take() {
                        self.composer.put_back(sent);
                        self.edited();
                    }
                    self.say(error);
                }
            }
        }
        let arrived: Vec<FromEngine> = match &self.link {
            Some(link) => link.inbox.try_iter().collect(),
            None => Vec::new(),
        };
        for message in arrived {
            match message {
                FromEngine::Event { turn_id, event } => {
                    // The turn read the words that were waiting for it.
                    if event["type"] == "queued_message_injected" && event["origin"].as_str().unwrap_or("user") == "user" {
                        self.waiting = None;
                    }
                    if let Some(turn) = self.turns.iter_mut().find(|t| t.turn_id == turn_id) {
                        turn.apply(&event);
                    }
                }
                FromEngine::Finished { turn_id } => self.end(&turn_id, TurnState::Done),
                FromEngine::Failed { turn_id, error } => {
                    let state = if error == "cancelled" { TurnState::Stopped } else { TurnState::Failed(error) };
                    self.end(&turn_id, state);
                }
                FromEngine::Checklist { thread_id, todos } => {
                    if self.thread_id.as_deref() == Some(thread_id.as_str()) {
                        self.checklist.set(&todos);
                    }
                }
                FromEngine::ProcessEnded(ended) => self.process_ended(ended),
                FromEngine::ReportLeftover { thread_id, summary, detail } => self.report_left_over(thread_id, summary, detail),
                FromEngine::Chats(result) => self.show_chats(result),
                FromEngine::Opened(result) => match result {
                    Ok(opened) => self.show_chat(opened),
                    Err(error) => self.say(error),
                },
            }
        }
        self.keep_stopping();
        self.follow_step_in_reader();
        self.wake_for_reports();
    }

    /// A step open in the reader may still be growing: the reader shows what
    /// the step holds now.
    fn follow_step_in_reader(&mut self) {
        let Some(Window::Reader { reader, step: Some((n, i)) }) = self.window.as_mut() else { return };
        match self.turns.get(*n).and_then(|turn| turn.steps.get(*i)) {
            Some(step) if step.outcome == Outcome::Running || step.detail.len() != reader.lines.len() => reader.lines.clone_from(&step.detail),
            Some(_) => {}
            // The chat it belonged to is gone from the screen.
            None => self.window = None,
        }
    }

    fn end(&mut self, turn_id: &str, state: TurnState) {
        let Some(turn) = self.turns.iter_mut().find(|t| t.turn_id == turn_id && t.state == TurnState::Running) else {
            return;
        };
        let finished = state == TurnState::Done;
        turn.end(state);
        // The work is done: the card folds to its title, as the app's does,
        // and what is under it is the answer. A click opens all of it.
        turn.folded = true;
        self.card_scroll = 0;
        self.quit_asked = None;
        self.stopping = None;
        self.turn_ended = Some(std::time::Instant::now());
        // Words the turn ended without reading. After a clean end they are
        // the next message; after a stop or a failure they go back into the
        // box (in front of anything typed since), for the user to decide.
        self.waiting = None;
        let unread = self.link.as_ref().zip(self.thread_id.as_ref()).and_then(|(link, thread)| link.take_unread(thread));
        if let Some(text) = unread {
            if finished {
                self.send(text.clone(), text, 0, None);
            } else {
                let mut back = Composer::default();
                back.insert(&text);
                self.composer.put_back(back);
                self.edited();
                self.say("Your waiting message is back in the box: Aurora stopped before reading it.");
            }
        }
    }

    /// The engine said turn `turn_id` finished, for tests with no engine.
    #[cfg(test)]
    pub(in crate::terminal_app) fn end_turn_for_tests(&mut self, turn_id: &str) {
        self.end(turn_id, TurnState::Done);
    }

    /// Esc while Aurora works: the Stop button.
    pub(super) fn stop(&mut self) -> bool {
        let Some(turn_id) = self.running().map(|t| t.turn_id.clone()) else { return false };
        if let Some(link) = &self.link {
            link.cancel(&turn_id);
            self.say("Stopping…");
        }
        // Asked again every frame until the turn ends ([`Self::keep_stopping`]).
        self.stopping = Some(turn_id);
        true
    }

    /// Ctrl+B, or a click on the running command's row: the desktop app's
    /// "Run in background". The command keeps running, the agent gets
    /// "moved to the background by the user" as its result and carries on,
    /// and it is told when the command ends.
    pub(super) fn to_background(&mut self) {
        let Some(call) = self.running().and_then(|turn| turn.running_command()).map(str::to_string) else {
            self.say("No command is running to send to the background.");
            return;
        };
        let moved = match &self.link {
            Some(link) => link.to_background(&call),
            None => Err("Aurora is still starting.".to_string()),
        };
        match moved {
            Ok(()) => self.say("Sent to the background. Aurora carries on and is told when it ends."),
            Err(error) => self.say(error),
        }
    }

    /// Stop was asked for and the turn is still running: ask again.
    ///
    /// In its first moments a turn is being set up (its model looked up, its
    /// chat read, its lock taken) and the engine does not know it yet, so a
    /// stop asked for then finds nothing to stop. Without asking again the
    /// screen said "Stopping…" and the turn ran on.
    fn keep_stopping(&mut self) {
        let Some(turn_id) = &self.stopping else { return };
        match (self.running().is_some_and(|turn| &turn.turn_id == turn_id), &self.link) {
            (true, Some(link)) => link.cancel(turn_id),
            _ => self.stopping = None,
        }
    }
}
