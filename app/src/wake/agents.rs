//! A sub-agent's report wakes its chat (`useIdleSubagentReport.ts`): when the
//! chat is open, in the middle or beside, nothing is running in it and nobody
//! is writing in its box. A chat that is not open waits until it is. What
//! waits is kept on disk and the turn itself is `aurora_engine_link`'s
//! (`Reports`, `wake_with_report`).

use aurora_engine_link::{EngineLink, Report, Reports};
use aurora_host::Host as _;
use aurora_panels::Kind;
use gpui_kit::{App, Context, Entity};

use crate::{app_log, look, pick::to_send, shell::Shell, side_chat::SideChat};

const FILE: &str = "waiting-agent-reports.json";

/// How a chat stands, wherever it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    pub running: bool,
    pub sending: bool,
    /// Words or pictures in its message box: the person goes first.
    pub writing: bool,
    /// Its saved model is read and may be sent with.
    pub model_ok: bool,
}

impl Seat {
    pub fn free(self) -> bool {
        !self.running && !self.sending && !self.writing && self.model_ok
    }
}

impl Shell {
    pub fn follow_agent_reports(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let (reports, problem) = Reports::load(look::folder().map(|folder| folder.join(FILE)));
        if let Some(problem) = problem {
            app_log::warn(&problem);
        }
        self.wakes.agents = reports;
        let events = link.events("agent_subagent");
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                // A sub-agent's own thread is no chat of the person's.
                let report = Report::of(&event).filter(|r| !r.chat.starts_with("agent_"));
                let Some(report) = report else {
                    continue;
                };
                let taken = this.update(cx, |this, cx| {
                    if let Err(error) = this.wakes.agents.take_in(report) {
                        app_log::warn(&error);
                    }
                    this.wake_agents(cx);
                    this.watch_parked(cx);
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        // What an earlier run left.
        self.watch_parked(cx);
    }

    /// Start a turn in every open chat that is free and has a report waiting.
    pub fn wake_agents(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        for chat in self.wakes.agents.chats() {
            let middle = self.selected.as_ref() == Some(&chat);
            let Some((seat, model, root)) = self.seat(&chat, cx) else {
                continue;
            };
            if !seat.free() {
                continue;
            }
            let Some(report) = self.wakes.agents.take(&chat) else {
                continue;
            };
            self.turn_models.insert(chat.clone(), model.clone());
            self.set_waking(&chat, middle, true, cx);
            let link = link.clone();
            cx.spawn(async move |this, cx| {
                let woken = link.wake_with_report(&root, &report, &model).await;
                let _ = this.update(cx, |this, cx| {
                    this.set_waking(&chat, middle, false, cx);
                    match woken {
                        Ok(_) => {
                            if let Err(error) = this.wakes.agents.done(&report) {
                                app_log::warn(&error);
                            }
                        }
                        Err(error) => {
                            app_log::warn(&format!("a chat was not woken: {error:#}"));
                            this.wakes.agents.failed(report);
                        }
                    }
                });
            })
            .detach();
        }
    }

    /// The chat as it stands, with the model its box names and its folder.
    /// `None` when it is open nowhere.
    pub(super) fn seat(&self, chat: &str, cx: &App) -> Option<(Seat, String, String)> {
        let root = self.rail.find(chat)?.0.root.clone();
        if self.selected.as_deref() == Some(chat) {
            let composer = self.composer.read(cx);
            let model = to_send(composer.model(cx));
            let seat = Seat {
                running: self.running.contains_key(chat),
                sending: self.sending,
                writing: composer.is_writing(cx) || self.side_chats.mini_is_writing(chat, cx),
                model_ok: model.is_some() && self.pick.is_known() && self.why_not_send(cx).is_none(),
            };
            return Some((seat, model.unwrap_or_default(), root));
        }
        let side = self.beside(chat, cx)?;
        let (mut seat, model) = side.read(cx).seat(cx);
        seat.writing |= self.side_chats.mini_is_writing(chat, cx);
        Some((seat, model, root))
    }

    /// The chat as it is open beside the one in the middle, or in the small
    /// window.
    pub(super) fn beside(&self, chat: &str, cx: &App) -> Option<Entity<SideChat>> {
        let listed = self.dock.as_ref().is_some_and(|dock| {
            dock.read(cx).tabs().any(|(_, tab)| tab.kind == Kind::Chat && tab.key == chat)
        });
        self.side_chats
            .get(chat)
            .filter(|_| listed)
            .or_else(|| self.side_chats.in_mini(chat, cx))
    }

    /// A report's turn is on its way: nothing else is sent into that chat.
    pub(super) fn set_waking(&mut self, chat: &str, middle: bool, on: bool, cx: &mut Context<Self>) {
        if middle {
            self.sending = on;
            self.sync_composer(cx);
        }
        for side in self.side_chats.get(chat).into_iter().chain(self.side_chats.in_mini(chat, cx)) {
            // After the shell's own update: the side chat reads the shell.
            cx.defer(move |cx| side.update(cx, |side, cx| side.set_waking(on, cx)));
        }
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
pub(crate) mod window_tests;

#[cfg(test)]
mod tests {
    use super::Seat;

    #[test]
    fn a_chat_is_woken_only_when_nothing_is_in_the_way() {
        let free = Seat { model_ok: true, ..Seat::default() };
        assert!(free.free());
        for busy in [
            Seat { running: true, ..free },
            Seat { sending: true, ..free },
            Seat { writing: true, ..free },
            Seat { model_ok: false, ..free },
        ] {
            assert!(!busy.free(), "{busy:?}");
        }
    }
}
