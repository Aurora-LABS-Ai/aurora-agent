//! The terminal app as the other end of a turn, for the engine's own tests.
//!
//! The terminal reads the engine's events by name and by field (`type`, `id`,
//! `delta`, `turn_id` …). Its own tests feed it events written by hand, which
//! proves the reading and nothing about what the engine really sends. A test
//! in `agent_runtime::host::tests` runs a scripted turn through the real
//! emitter into [`Watcher`] and looks at the rows the chat would draw, so a
//! renamed field or event shows up as a failing test, not as an empty card
//! in front of the user.

use std::sync::mpsc::Receiver;

use super::engine::{sink_for_tests, FromEngine};
use super::transcript::{Outcome, Turn, TurnState};
use crate::host_events::Events;

pub(crate) struct Watcher {
    events: Events,
    inbox: Receiver<FromEngine>,
}

/// One turn as the chat shows it.
#[derive(Debug, PartialEq)]
pub(crate) struct Shown {
    /// Each row of the work card: its kind ("Read", "Thought", "Note"…), its
    /// label, and whether it failed.
    pub rows: Vec<(String, String, bool)>,
    pub answer: String,
    /// "done", "stopped", or the failure's words.
    pub ended: String,
    pub context_tokens: Option<u32>,
}

impl Watcher {
    pub fn new() -> Self {
        let (events, inbox) = sink_for_tests();
        Self { events, inbox }
    }

    /// What the engine is given as its event sink.
    pub fn events(&self) -> Events {
        self.events.clone()
    }

    /// Everything said about `turn_id` so far, as the chat shows it. `None`
    /// until the turn has ended.
    pub fn turn(&self, turn_id: &str) -> Option<Shown> {
        let mut turn = Turn::new(turn_id, "", 0);
        for message in self.inbox.try_iter() {
            match message {
                FromEngine::Event { turn_id: id, event } if id == turn_id => turn.apply(&event),
                FromEngine::Finished { turn_id: id } if id == turn_id => turn.end(TurnState::Done),
                FromEngine::Failed { turn_id: id, error } if id == turn_id => {
                    turn.end(if error == "cancelled" { TurnState::Stopped } else { TurnState::Failed(error) });
                }
                _ => {}
            }
        }
        let ended = match &turn.state {
            TurnState::Running => return None,
            TurnState::Done => "done".to_string(),
            TurnState::Stopped => "stopped".to_string(),
            TurnState::Failed(error) => error.clone(),
        };
        Some(Shown {
            rows: turn.steps.iter().map(|s| (s.kind.clone(), s.label.clone(), s.outcome == Outcome::Failed)).collect(),
            answer: turn.answer.clone(),
            ended,
            context_tokens: turn.context_tokens,
        })
    }
}
