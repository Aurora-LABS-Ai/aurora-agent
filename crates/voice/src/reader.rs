//! Read aloud: says a reply while it is written (`read-aloud.ts`).
//!
//! Only the chat that is open is read. Leaving it, starting the microphone, a
//! new turn in it, or the stop button ends the speech, and the rest of that
//! turn stays quiet. The agent is told nothing about any of this.
//!
//! No sound is made here: the message box asks [`Reader::next`] for the next
//! sentence, has the engine speak it, and plays what [`Reader::spoken`] gives.

use std::collections::{HashMap, VecDeque};

use aurora_chat_model::{ChatEvent, Item};
use serde_json::Value;

use crate::settings::ReadAloudSettings;
use crate::spoken::{spoken_title, Piece, SpokenText};

/// Quiet before a sentence, and before a new paragraph or heading (seconds).
pub const SENTENCE_GAP: f32 = 0.12;
pub const PART_GAP: f32 = 0.45;
/// Speech made ahead of what is heard. More would only be thrown away by a stop.
const AHEAD_SECONDS: f32 = 8.0;
/// The tool with which the agent names what it does next.
const CHAPTER_TOOL: &str = "chapter";

/// A sentence to have spoken (`read_aloud_speak`).
#[derive(Debug, PartialEq)]
pub struct Say {
    pub args: Value,
    pub gap: f32,
    round: u64,
}

#[derive(Default)]
struct Turn {
    /// The stop count when it began: after a stop it stays quiet.
    started: u64,
    spoken: SpokenText,
    /// Said since the model call began, and what of that a retry has repeated.
    said: Vec<String>,
    repeated: VecDeque<String>,
    /// How much of each reply text has arrived, by item.
    heard: HashMap<String, usize>,
    chapters: Vec<String>,
}

#[derive(Default)]
pub struct Reader {
    settings: Option<ReadAloudSettings>,
    open: Option<String>,
    queue: VecDeque<Piece>,
    /// The chat whose words are queued; `None` for a voice sample.
    thread: Option<String>,
    round: u64,
    /// A sentence is being made.
    making: bool,
    /// Seconds of made speech not yet heard, as last reported.
    ahead: f32,
    turns: HashMap<String, Turn>,
    /// The speaker must be cut off.
    stop: bool,
}

impl Reader {
    pub fn set_settings(&mut self, settings: ReadAloudSettings) {
        if !settings.enabled && self.settings.as_ref().is_some_and(|s| s.enabled) {
            self.silence();
        }
        self.settings = Some(settings);
    }

    /// The chat on screen. Leaving the one being read ends the reading.
    pub fn set_open_chat(&mut self, chat: Option<String>) {
        if self.open != chat && self.thread.is_some() && self.thread != chat && self.speaking() {
            self.silence();
        }
        self.open = chat;
    }

    /// Something is being said, or about to be.
    pub fn speaking(&self) -> bool {
        self.making || !self.queue.is_empty() || self.ahead > 0.0
    }

    /// Stop talking now. Turns already being read stay quiet to their end.
    pub fn silence(&mut self) {
        self.round += 1;
        self.queue.clear();
        self.making = false;
        self.ahead = 0.0;
        self.stop = true;
    }

    /// The user stopped this chat's turn: the rest is not wanted either.
    pub fn silence_thread(&mut self, chat: &str) {
        if self.thread.as_deref() == Some(chat) || self.open.as_deref() == Some(chat) {
            self.silence();
        }
    }

    /// Whether the speaker has to be cut off now. Asking clears it.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop)
    }

    /// What the speaker still has to play, in seconds.
    pub fn set_ahead(&mut self, seconds: f32) {
        self.ahead = seconds.max(0.0);
    }

    /// The next sentence to have spoken, one at a time.
    pub fn next(&mut self) -> Option<Say> {
        if self.making || self.ahead > AHEAD_SECONDS {
            return None;
        }
        let settings = self.settings.as_ref()?;
        let piece = self.queue.pop_front()?;
        self.making = true;
        Some(Say {
            args: settings.speak_args(&piece.text),
            gap: if piece.starts_part { PART_GAP } else { SENTENCE_GAP },
            round: self.round,
        })
    }

    /// The engine's answer for `say`: what to play, or why nothing is read. A
    /// failure of speech already silenced ends nothing that came after it.
    pub fn spoken<T>(&mut self, say: &Say, answer: Result<T, String>) -> Result<Option<T>, String> {
        if say.round != self.round {
            return Ok(None);
        }
        self.making = false;
        match answer {
            Ok(sound) => Ok(Some(sound)),
            Err(reason) => {
                self.silence();
                Err(reason)
            }
        }
    }

    /// Let the user hear a voice from Settings.
    pub fn sample(&mut self, voice: &str) {
        self.silence();
        self.enqueue(
            vec![Piece {
                text: format!("Hi, I'm {voice}. This is how I sound when I read a reply to you."),
                starts_part: false,
            }],
            None,
        );
    }

    fn enqueue(&mut self, pieces: Vec<Piece>, chat: Option<String>) {
        if !pieces.is_empty() {
            self.thread = chat;
            self.queue.extend(pieces);
        }
    }

    /// Follow a turn as the window hears it.
    pub fn event(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::TurnStarted { chat_id, .. } => self.turn_started(chat_id),
            ChatEvent::TextDelta { chat_id, item_id, text } => {
                // Arguments and thoughts have their own events; only the
                // reply's words are known by having been upserted as such.
                let known = self.turns.get(chat_id).is_some_and(|t| t.heard.contains_key(item_id));
                if known {
                    self.text(chat_id, item_id, text);
                }
            }
            ChatEvent::ItemUpsert { chat_id, item } => match item {
                Item::Assistant { id, markdown } => {
                    let heard = self.turns.get(chat_id).and_then(|t| t.heard.get(id).copied());
                    match heard {
                        // Its text came again from the start: a retry.
                        Some(length) if markdown.len() < length => {
                            self.discard_attempt(chat_id);
                            if let Some(turn) = self.turns.get_mut(chat_id) {
                                turn.heard.insert(id.clone(), 0);
                            }
                            self.text(chat_id, id, markdown);
                        }
                        // The whole text again: say only what is new.
                        Some(length) => {
                            if let Some(more) = markdown.get(length..) {
                                self.text(chat_id, id, more);
                            }
                        }
                        None => {
                            self.turns.entry(chat_id.clone()).or_default().heard.insert(id.clone(), 0);
                            self.text(chat_id, id, markdown);
                        }
                    }
                }
                Item::Tool { id, call, .. } => {
                    self.break_text(chat_id);
                    if call.tool == CHAPTER_TOOL && call.args_complete {
                        let title = serde_json::from_str::<Value>(&call.args)
                            .ok()
                            .and_then(|args| args["title"].as_str().map(str::to_string));
                        if let Some(title) = title {
                            self.chapter(chat_id, id, &title);
                        }
                    }
                }
                Item::Thinking { .. } => self.break_text(chat_id),
                _ => {}
            },
            ChatEvent::TurnFinished { chat_id, .. } | ChatEvent::TurnFailed { chat_id, .. } => {
                self.break_text(chat_id);
                self.turns.remove(chat_id);
            }
            _ => {}
        }
    }

    pub fn turn_started(&mut self, chat: &str) {
        // A new turn in the chat being read replaces the last one's reading.
        if self.open.as_deref() == Some(chat) && self.speaking() {
            self.silence();
        }
        self.turns.insert(chat.to_string(), Turn { started: self.round, ..Turn::default() });
    }

    /// More of a reply's words.
    pub fn text(&mut self, chat: &str, item: &str, delta: &str) {
        let turn = self.turns.entry(chat.to_string()).or_default();
        *turn.heard.entry(item.to_string()).or_default() += delta.len();
        let pieces = turn.spoken.push(delta);
        self.say(chat, pieces);
    }

    /// Something other than text comes now: say what is left of the paragraph.
    pub fn break_text(&mut self, chat: &str) {
        let Some(turn) = self.turns.get_mut(chat) else { return };
        let pieces = turn.spoken.flush();
        self.say(chat, pieces);
        if let Some(turn) = self.turns.get_mut(chat) {
            turn.repeated.clear();
        }
    }

    fn chapter(&mut self, chat: &str, id: &str, title: &str) {
        let Some(turn) = self.turns.get_mut(chat) else { return };
        if turn.chapters.iter().any(|seen| seen == id) {
            return;
        }
        turn.chapters.push(id.to_string());
        let text = spoken_title(title);
        if !text.is_empty() {
            self.say(chat, vec![Piece { text, starts_part: true }]);
        }
    }

    /// A model call's text was thrown away and comes again from its start.
    pub fn discard_attempt(&mut self, chat: &str) {
        if let Some(turn) = self.turns.get_mut(chat) {
            turn.spoken = SpokenText::default();
            turn.repeated = std::mem::take(&mut turn.said).into();
        }
    }

    fn say(&mut self, chat: &str, pieces: Vec<Piece>) {
        let enabled = self.settings.as_ref().is_some_and(|s| s.enabled);
        let open = self.open.as_deref() == Some(chat);
        let round = self.round;
        let Some(turn) = self.turns.get_mut(chat) else { return };
        if !enabled || !open || turn.started != round {
            return;
        }
        turn.said.extend(pieces.iter().map(|p| p.text.clone()));
        let mut fresh = Vec::new();
        for piece in pieces {
            match turn.repeated.front() {
                Some(next) if *next == piece.text => {
                    turn.repeated.pop_front();
                }
                // The retry took another way; from here everything is new.
                _ => {
                    turn.repeated.clear();
                    fresh.push(piece);
                }
            }
        }
        self.enqueue(fresh, Some(chat.to_string()));
    }
}

#[cfg(test)]
mod tests;
