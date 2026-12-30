//! The engine's live events as [`ChatEvent`]s.
//!
//! Events carry only a turn id, so a turn is registered ([`Live::begin`])
//! before it is sent. Events of turns this link did not start (sub-agents)
//! are ignored.
//!
//! Item ids are positional, `t{turn}-{n}`, and tool items use the call's id,
//! counted exactly as `saved.rs` counts them, so a reopened chat has the ids
//! the live one had.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aurora_chat_model::{push_tail, ChatEvent, EventKind, Item, Picture, ToolStatus};
use serde_json::Value;

use crate::card::{self, Outcome};
use crate::pictures;
use crate::saved;
use crate::tool_text;

/// The row of a tool refused because nothing could ask for approval.
pub const NO_APPROVAL: &str = "Refused: this window cannot ask for your approval yet";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Assistant,
    Thinking,
}

/// The thought or words being written.
struct Open {
    id: String,
    kind: Kind,
    started_at: i64,
    /// For a thought's upserts.
    text: String,
}

/// A call between its first byte and its result.
struct Running {
    name: String,
    input: Value,
    /// The arguments as they arrive, before they are whole.
    arriving: String,
    output: String,
    complete: bool,
    started_at: i64,
}

#[derive(Default)]
struct Turn {
    chat_id: String,
    /// The position of this turn in its chat.
    number: u32,
    started_at: i64,
    text: String,
    pictures: Vec<Picture>,
    /// A turn a background command's ending started, not the person: its one
    /// line, shown where a message of theirs would be.
    report: Option<String>,
    /// It is a sub-agent's report: its name.
    report_agent: Option<String>,
    open: Option<Open>,
    /// Text that is only spaces so far: it gets no item until it says more.
    blank: Option<(Kind, String)>,
    tools: HashMap<String, Running>,
    refused: HashSet<String>,
    /// Pills of messages typed during this reply, not yet handed to the window.
    pills: Vec<(String, Vec<saved::Pill>)>,
    ids: u32,
    /// Items of this turn after the user's, requests left out.
    events: u32,
    /// The request being streamed: when it began, tokens written, estimated.
    request_at: i64,
    usage: Option<(u32, bool)>,
}

impl Turn {
    fn next_id(&mut self) -> String {
        self.ids += 1;
        format!("t{}-{}", self.number, self.ids)
    }

    fn upsert(&self, item: Item) -> ChatEvent {
        ChatEvent::ItemUpsert { chat_id: self.chat_id.clone(), item }
    }

    fn user(&self, ended_at: Option<i64>) -> ChatEvent {
        if let Some(line) = &self.report {
            if let Some(name) = &self.report_agent {
                // As the saved chat reads back (`saved.rs`, "agent_report").
                return self.upsert(Item::Event {
                    id: format!("t{}-1", self.number),
                    kind: EventKind::AgentReport,
                    title: name.clone(),
                    text: line.as_str().into(),
                });
            }
            // As the saved chat reads back (`saved.rs`, "process").
            return self.upsert(Item::Event {
                id: format!("t{}-1", self.number),
                kind: EventKind::BackgroundEnded,
                title: tool_text::one_line(line),
                text: line.as_str().into(),
            });
        }
        self.upsert(Item::User {
            id: format!("t{}-user", self.number),
            text: self.text.clone(),
            started_at: Some(self.started_at),
            ended_at,
            pictures: self.pictures.clone(),
        })
    }

    /// The open thought or words are done: a thought learns how long it took.
    fn close(&mut self, now: i64) -> Option<ChatEvent> {
        self.blank = None;
        let open = self.open.take()?;
        (open.kind == Kind::Thinking).then(|| {
            self.upsert(Item::Thinking {
                id: open.id,
                text: open.text,
                started_at: Some(open.started_at),
                duration_ms: u64::try_from(now - open.started_at).ok(),
            })
        })
    }

    fn words(&mut self, kind: Kind, piece: &str, now: i64) -> Vec<ChatEvent> {
        if piece.is_empty() {
            return Vec::new();
        }
        if let Some(open) = self.open.as_mut().filter(|open| open.kind == kind) {
            open.text.push_str(piece);
            return vec![ChatEvent::TextDelta {
                chat_id: self.chat_id.clone(),
                item_id: open.id.clone(),
                text: piece.to_string(),
            }];
        }
        // Spaces of this kind held so far stay in front of what follows.
        let mut held = match std::mem::take(&mut self.blank) {
            Some((held_kind, held)) if held_kind == kind => held,
            _ => String::new(),
        };
        let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
        held.push_str(piece);
        if held.trim().is_empty() {
            self.blank = Some((kind, held));
            return out;
        }
        let text = held;
        let id = self.next_id();
        self.events += 1;
        self.open = Some(Open { id: id.clone(), kind, started_at: now, text: text.clone() });
        out.push(self.upsert(text_item(kind, id, text, now)));
        out
    }

    fn event(&mut self, kind: EventKind, title: String, text: &str) -> ChatEvent {
        self.events += 1;
        let id = self.next_id();
        self.upsert(Item::Event { id, kind, title, text: text.into() })
    }

    /// The card of a call that is still arriving or running.
    fn running(&self, id: &str) -> Option<ChatEvent> {
        let running = self.tools.get(id)?;
        let mut item = card::item(id, &running.name, &running.input, Outcome::Running);
        if let Item::Tool { summary, call, .. } = &mut item {
            let call = Arc::make_mut(call);
            call.started_ms = Some(running.started_at);
            call.output = running.output.as_str().into();
            if !running.complete {
                call.args = running.arriving.as_str().into();
                call.args_complete = false;
                summary.clear();
            }
        }
        Some(self.upsert(item))
    }

    /// A piece of a call's arguments; the engine sends all of them so far.
    fn arriving(&mut self, id: &str, name: &str, arguments: &str, now: i64) -> Vec<ChatEvent> {
        if let Some(running) = self.tools.get_mut(id) {
            let Some(more) = arguments.strip_prefix(running.arriving.as_str()) else {
                running.arriving = arguments.to_string();
                return self.running(id).into_iter().collect();
            };
            if running.complete || more.is_empty() {
                return Vec::new();
            }
            let text = more.to_string();
            running.arriving.push_str(&text);
            return vec![ChatEvent::ArgsDelta {
                chat_id: self.chat_id.clone(),
                item_id: id.to_string(),
                text,
            }];
        }
        let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
        // Which tool `call_tool` carries is not known until it is whole.
        if name == "call_tool" || tool_text::is_hidden(name, &Value::Null) {
            return out;
        }
        self.events += 1;
        let running = Running {
            name: name.to_string(),
            input: Value::Null,
            arriving: arguments.to_string(),
            output: String::new(),
            complete: false,
            started_at: now,
        };
        self.tools.insert(id.to_string(), running);
        out.extend(self.running(id));
        out
    }

    /// The call's arguments are whole.
    fn call(&mut self, id: &str, name: &str, input: &Value, now: i64) -> Vec<ChatEvent> {
        let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
        if id.is_empty() || tool_text::is_hidden(name, input) {
            return out;
        }
        match self.tools.get_mut(id) {
            Some(running) if running.complete && running.input == *input => return out,
            Some(running) => {
                running.name = name.to_string();
                running.input = input.clone();
                running.complete = true;
            }
            None => {
                self.events += 1;
                let running = Running {
                    name: name.to_string(),
                    input: input.clone(),
                    arriving: String::new(),
                    output: String::new(),
                    complete: true,
                    started_at: now,
                };
                self.tools.insert(id.to_string(), running);
            }
        }
        out.extend(self.running(id));
        out
    }

    fn finish(&mut self, id: &str, outcome: Outcome, now: i64) -> Option<ChatEvent> {
        let running = self.tools.remove(id)?;
        let mut item = card::item(id, &running.name, &running.input, outcome);
        if let Item::Tool { summary, call, .. } = &mut item {
            let call = Arc::make_mut(call);
            call.started_ms = Some(running.started_at);
            call.ended_ms = Some(now);
            call.output = running.output.into();
            if self.refused.contains(id) {
                *summary = NO_APPROVAL.to_string();
            }
        }
        Some(self.upsert(item))
    }

    fn apply(&mut self, event: &Value, now: i64) -> Vec<ChatEvent> {
        let field = |key: &str| event[key].as_str().unwrap_or_default();
        match field("type") {
            "stream_attempt_started" => {
                self.request_at = now;
                self.usage = None;
                Vec::new()
            }
            "thinking" => self.words(Kind::Thinking, field("text"), now),
            "text_delta" => self.words(Kind::Assistant, field("delta"), now),
            // A retried stream starts again: empty what it had written. The
            // item stays open, so the new text goes into it.
            "partial_reply_discarded" => {
                self.blank = None;
                let Some(open) = self.open.as_mut() else { return Vec::new() };
                open.text.clear();
                let item = text_item(open.kind, open.id.clone(), String::new(), open.started_at);
                vec![self.upsert(item)]
            }
            "tool_use_delta" => self.arriving(field("id"), field("name"), field("arguments"), now),
            "tool_use" | "tool_execution_start" => {
                self.call(field("id"), field("name"), &event["input"], now)
            }
            "tool_execution_result" => {
                let outcome = Outcome::Done {
                    content: field("content"),
                    is_error: event["is_error"].as_bool().unwrap_or(false),
                };
                self.finish(field("id"), outcome, now).into_iter().collect()
            }
            "usage" => {
                let written = event["output_tokens"].as_u64().unwrap_or(0);
                let written = u32::try_from(written).unwrap_or(u32::MAX);
                // A provider may report one request in parts; the largest stands.
                let best = self.usage.map_or(written, |(had, _)| had.max(written));
                self.usage = Some((best, event["estimated"] == true));
                Vec::new()
            }
            "message_stop" => {
                let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
                if let Some((output_tokens, estimated)) = self.usage.take() {
                    let (id, events) = (self.next_id(), self.events);
                    let ms = u64::try_from(now - self.request_at).ok().filter(|ms| *ms > 0);
                    out.push(self.upsert(Item::Request { id, events, output_tokens, ms, estimated }));
                }
                out
            }
            "queued_message_injected" => {
                let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
                let text = field("text");
                out.push(match event["origin"].as_str() {
                    Some("process") => {
                        self.event(EventKind::BackgroundEnded, tool_text::one_line(text), text)
                    }
                    Some("subagent") => {
                        let name = event["agent"]["name"].as_str().unwrap_or("Agent").to_string();
                        self.event(EventKind::AgentReport, name, text)
                    }
                    _ => {
                        self.events += 1;
                        let id = self.next_id();
                        let (text, pictures) = pictures::split(text);
                        let started_at = Some(now);
                        let pills = saved::injected_pills(&event["chips"]);
                        if !pills.is_empty() {
                            self.pills.push((id.clone(), pills));
                        }
                        self.upsert(Item::User { id, text, started_at, ended_at: None, pictures })
                    }
                });
                out
            }
            "compaction_completed" => {
                let mut out: Vec<ChatEvent> = self.close(now).into_iter().collect();
                let k = |key: &str| event[key].as_u64().unwrap_or(0) / 1_000;
                let summary = format!("{}k → {}k tokens", k("before_tokens"), k("after_tokens"));
                out.push(self.event(EventKind::Compaction, "Context summarised".into(), &summary));
                out
            }
            _ => Vec::new(),
        }
    }
}

fn text_item(kind: Kind, id: String, text: String, started_at: i64) -> Item {
    match kind {
        Kind::Assistant => Item::Assistant { id, markdown: text },
        Kind::Thinking => {
            Item::Thinking { id, text, started_at: Some(started_at), duration_ms: None }
        }
    }
}

/// The turns this link is running.
#[derive(Default)]
pub struct Live {
    turns: HashMap<String, Turn>,
}

impl Live {
    /// Register a turn before it is sent: it starts, and the user's words
    /// are its first item. `number`: how many turns the chat already holds.
    pub fn begin(
        &mut self,
        turn_id: &str,
        chat_id: &str,
        text: &str,
        pictures: Vec<Picture>,
        number: u32,
        now: i64,
    ) -> Vec<ChatEvent> {
        let turn = Turn {
            chat_id: chat_id.to_string(),
            number,
            started_at: now,
            request_at: now,
            text: text.to_string(),
            pictures,
            ..Turn::default()
        };
        self.open_turn(turn_id, turn, now)
    }

    /// A turn started by a background command's ending.
    pub fn begin_report(
        &mut self,
        turn_id: &str,
        chat_id: &str,
        line: &str,
        agent: Option<String>,
        number: u32,
        now: i64,
    ) -> Vec<ChatEvent> {
        let turn = Turn {
            chat_id: chat_id.to_string(),
            number,
            started_at: now,
            request_at: now,
            report: Some(line.to_string()),
            report_agent: agent,
            // The line is the turn's first item.
            ids: 1,
            events: 1,
            ..Turn::default()
        };
        self.open_turn(turn_id, turn, now)
    }

    fn open_turn(&mut self, turn_id: &str, turn: Turn, now: i64) -> Vec<ChatEvent> {
        let started = ChatEvent::TurnStarted {
            chat_id: turn.chat_id.clone(),
            turn_id: turn_id.to_string(),
            started_at: now,
        };
        let out = vec![started, turn.user(None)];
        self.turns.insert(turn_id.to_string(), turn);
        out
    }

    /// One engine event, by its channel name.
    pub fn handle(&mut self, channel: &str, payload: &Value, now: i64) -> Vec<ChatEvent> {
        let turn_id = payload["turn_id"].as_str().or_else(|| payload["turnId"].as_str()).unwrap_or_default();
        // A running command's output names only its tool call.
        if let Some(call_id) = channel.strip_prefix("shell-stream-") {
            return self.output(call_id, payload["data"].as_str().unwrap_or_default());
        }
        match channel {
            "agent_event" => match self.turns.get_mut(turn_id) {
                Some(turn) => turn.apply(&payload["event"], now),
                None => Vec::new(),
            },
            "agent_permission_request" => {
                let Some(turn) = self.turns.get_mut(turn_id) else { return Vec::new() };
                let id = payload["toolUseId"].as_str().unwrap_or_default().to_string();
                turn.refused.insert(id.clone());
                let mut event = turn.running(&id);
                if let Some(ChatEvent::ItemUpsert { item: Item::Tool { summary, status, .. }, .. }) = &mut event {
                    *summary = NO_APPROVAL.to_string();
                    *status = ToolStatus::Failed;
                }
                event.into_iter().collect()
            }
            "agent_turn_complete" => self.end(turn_id, None, now),
            "agent_turn_error" => {
                let error = payload["error"].as_str().unwrap_or("the turn failed");
                // The user stopped it: a finished turn, not a failed one.
                self.end(turn_id, Some(error).filter(|e| *e != "cancelled"), now)
            }
            _ => Vec::new(),
        }
    }

    fn output(&mut self, call_id: &str, data: &str) -> Vec<ChatEvent> {
        if data.is_empty() {
            return Vec::new();
        }
        for turn in self.turns.values_mut() {
            if let Some(running) = turn.tools.get_mut(call_id) {
                // Kept for the card only, and sent again with it: the end of
                // it. The saved chat and the result come from the engine.
                push_tail(&mut running.output, data);
                return vec![ChatEvent::OutputDelta {
                    chat_id: turn.chat_id.clone(),
                    item_id: call_id.to_string(),
                    text: data.to_string(),
                }];
            }
        }
        Vec::new()
    }

    /// A turn ends once; a second word about it says nothing. Calls still
    /// running end with it.
    fn end(&mut self, turn_id: &str, error: Option<&str>, now: i64) -> Vec<ChatEvent> {
        let Some(mut turn) = self.turns.remove(turn_id) else { return Vec::new() };
        let mut out: Vec<ChatEvent> = turn.close(now).into_iter().collect();
        let unfinished: Vec<String> = turn.tools.keys().cloned().collect();
        for id in unfinished {
            out.extend(turn.finish(&id, Outcome::Lost, now));
        }
        out.push(turn.user(Some(now)));
        let (chat_id, turn_id) = (turn.chat_id, turn_id.to_string());
        out.push(match error {
            Some(error) => ChatEvent::TurnFailed { chat_id, turn_id, error: error.to_string() },
            None => ChatEvent::TurnFinished { chat_id, turn_id },
        });
        out
    }

    /// The pills that came in since last asked, as (chat, item, pills).
    pub fn take_pills(&mut self) -> Vec<(String, String, Vec<saved::Pill>)> {
        self.turns
            .values_mut()
            .flat_map(|turn| {
                let chat = turn.chat_id.clone();
                std::mem::take(&mut turn.pills)
                    .into_iter()
                    .map(move |(item, pills)| (chat.clone(), item, pills))
            })
            .collect()
    }

    /// The chat of a running turn of ours.
    pub fn chat_of(&self, turn_id: &str) -> Option<String> {
        self.turns.get(turn_id).map(|turn| turn.chat_id.clone())
    }

    pub fn is_running(&self, turn_id: &str) -> bool {
        self.turns.contains_key(turn_id)
    }
}

#[cfg(test)]
mod tests;
