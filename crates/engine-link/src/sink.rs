//! What the engine emits, on its way to the window: the sink it is given, and
//! the one task that turns events into [`ChatEvent`]s and prompts in order.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use aurora_chat_model::{ChatEvent, Picture, PromptEvent, QuestionAnswer};
use aurora_lib::native::{self, AgentRegistry, EventSink};
use aurora_lib::tools::permissions::PermissionRouter;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::coalesce::Coalescer;
use crate::context;
use crate::host_impl::Listeners;
use crate::live::Live;
use crate::prompts::{Prompts, Reply};

pub enum Raw {
    Begin {
        turn_id: String,
        chat_id: String,
        text: String,
        pictures: Vec<Picture>,
        number: u32,
        /// The line of a turn a background command's ending started.
        report: Option<String>,
        /// A sub-agent's report started it: its name; `report` is its words.
        agent: Option<String>,
    },
    Event { channel: String, payload: Value },
    IsRunning { turn_id: String, answer: oneshot::Sender<bool> },
    /// Keep this turn's events back: it is not yet known to happen.
    Hold { turn_id: String },
    /// It happens: its `Begin`, then what was kept.
    Release(Box<Raw>),
    /// It was refused: what was kept is thrown away.
    Drop { turn_id: String },
    /// The window can show approvals and questions.
    DrawPrompts(async_channel::Sender<PromptEvent>),
    Approve { tool_use_id: String, allow: bool, done: oneshot::Sender<Result<(), String>> },
    Answer {
        tool_use_id: String,
        answers: Option<Vec<QuestionAnswer>>,
        done: oneshot::Sender<Result<(), String>>,
    },
    RefuseChat { chat_id: String },
    RefuseTurn { turn_id: String },
    RefuseAll,
    /// `aurora answer` or an agent answered the question (`outside.rs`).
    AnsweredOutside {
        turn_id: String,
        tool_use_id: String,
        content: String,
        done: oneshot::Sender<Result<(), String>>,
    },
}

/// The engine is trying a model call again: `{chatId, attempt, maxAttempts,
/// reason}`, for the window's "retrying" line.
pub const RETRYING: &str = "native_retrying";

fn retrying(chat: &str, payload: &Value) -> Option<Value> {
    let event = &payload["event"];
    (event["type"] == "partial_reply_discarded").then(|| {
        serde_json::json!({
            "chatId": chat,
            "attempt": event["attempt"],
            "maxAttempts": event["max_attempts"],
            "reason": event["reason"],
        })
    })
}

/// An answered question as the event that finishes its call.
fn finished_call(reply: &Reply) -> Option<Value> {
    match reply {
        Reply::Tool { turn_id, tool_use_id, content, is_error } => Some(serde_json::json!({
            "turnId": turn_id,
            "event": {"type": "tool_execution_result", "id": tool_use_id,
                      "content": content, "is_error": is_error},
        })),
        Reply::Approval { .. } => None,
    }
}

fn epoch_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub struct WindowSink {
    pub raw: mpsc::UnboundedSender<Raw>,
    /// Parts of the window listening by event name (`Host::events`).
    pub listeners: Listeners,
}

impl EventSink for WindowSink {
    fn emit_value(&self, event: &str, payload: Value) {
        // What every real sink does first (the LED strips follow the turn).
        native::observe(event, &payload);
        self.listeners.send(event, &payload);
        if matches!(
            event,
            "agent_event"
                | "agent_turn_complete"
                | "agent_turn_error"
                | "agent_permission_request"
                | "agent_tool_pending"
        ) || (event.starts_with("shell-stream-") && !event.starts_with("shell-stream-error-"))
        {
            // Fails only once the link is shutting down.
            let _ = self.raw.send(Raw::Event { channel: event.to_string(), payload });
        }
    }
}

/// The turn an engine event belongs to.
fn turn_of(payload: &Value) -> Option<&str> {
    payload["turnId"].as_str().or_else(|| payload["turn_id"].as_str())
}

pub struct Pump {
    pub out: async_channel::Sender<ChatEvent>,
    pub listeners: Listeners,
    pub registry: Arc<AgentRegistry>,
    pub permissions: Arc<PermissionRouter>,
    /// The link's pills by chat and item, for a message typed during a reply.
    pub chips: Arc<std::sync::Mutex<std::collections::HashMap<String, crate::MessageChips>>>,
}

impl Pump {
    fn deliver(&self, reply: Reply) -> Result<(), String> {
        match reply {
            Reply::Approval { turn_id, tool_name, allow } => self
                .permissions
                .resolve(&turn_id, &tool_name, allow)
                .map_err(|_| "the tool stopped waiting for that answer".to_string()),
            Reply::Tool { turn_id, tool_use_id, content, is_error } => {
                self.registry.post_tool_result(&turn_id, &tool_use_id, content, is_error)
            }
        }
    }

    /// A refusal nobody is waiting to hear about. A turn that was stopped has
    /// often already let go of the request, which is the same no.
    fn refuse(&self, replies: impl IntoIterator<Item = Reply>) {
        for reply in replies {
            if let Err(error) = self.deliver(reply) {
                native::log_info("native-window", &format!("nothing left to refuse: {error}"));
            }
        }
    }

    fn answer(&self, reply: Result<Reply, String>, done: oneshot::Sender<Result<(), String>>) {
        // Fails only when the window stopped waiting for the outcome.
        let _ = done.send(reply.and_then(|reply| self.deliver(reply)));
    }

    pub async fn run(self, mut inbox: mpsc::UnboundedReceiver<Raw>) {
        let (mut live, mut join) = (Live::default(), Coalescer::default());
        let mut prompts = Prompts::default();
        // Turns whose events are kept back, and what is to be handled before
        // anything new.
        let mut held: HashMap<String, Vec<Raw>> = HashMap::new();
        let mut first: VecDeque<Raw> = VecDeque::new();
        loop {
            let raw = match (first.pop_front(), join.due()) {
                (Some(raw), _) => Some(raw),
                (None, Some(due)) => tokio::select! {
                    raw = inbox.recv() => raw,
                    () = tokio::time::sleep_until(due.into()) => {
                        if let Some(event) = join.flush(Instant::now()) {
                            let _ = self.out.try_send(event);
                        }
                        continue;
                    }
                },
                (None, None) => inbox.recv().await,
            };
            let Some(raw) = raw else { break };
            if let Raw::Event { payload, .. } = &raw {
                if let Some(kept) = turn_of(payload).and_then(|turn| held.get_mut(turn)) {
                    kept.push(raw);
                    continue;
                }
            }
            let events = match raw {
                Raw::Begin { turn_id, chat_id, text, pictures, number, report, agent } => match report {
                    Some(line) => {
                        live.begin_report(&turn_id, &chat_id, &line, agent, number, epoch_ms())
                    }
                    None => live.begin(&turn_id, &chat_id, &text, pictures, number, epoch_ms()),
                },
                Raw::IsRunning { turn_id, answer } => {
                    let _ = answer.send(live.is_running(&turn_id));
                    Vec::new()
                }
                Raw::DrawPrompts(drawer) => {
                    prompts.draw_on(drawer);
                    Vec::new()
                }
                Raw::Approve { tool_use_id, allow, done } => {
                    self.answer(prompts.answer_approval(&tool_use_id, allow), done);
                    Vec::new()
                }
                Raw::Answer { tool_use_id, answers, done } => {
                    let reply = prompts.answer_questions(&tool_use_id, answers.as_deref());
                    let finished = reply.as_ref().ok().and_then(finished_call);
                    self.answer(reply, done);
                    // The engine reports no result for a call the window
                    // answers, so the call is finished here; left alone it
                    // reads as failed.
                    finished.map_or_else(Vec::new, |event| {
                        live.handle("agent_event", &event, epoch_ms())
                    })
                }
                Raw::RefuseChat { chat_id } => {
                    self.refuse(prompts.refuse(|_, chat| chat == chat_id));
                    Vec::new()
                }
                Raw::RefuseTurn { turn_id } => {
                    self.refuse(prompts.refuse(|turn, _| turn == turn_id));
                    Vec::new()
                }
                Raw::RefuseAll => {
                    self.refuse(prompts.refuse(|_, _| true));
                    Vec::new()
                }
                Raw::Hold { turn_id } => {
                    held.insert(turn_id, Vec::new());
                    Vec::new()
                }
                Raw::Release(begin) => {
                    if let Raw::Begin { turn_id, .. } = begin.as_ref() {
                        let kept = held.remove(turn_id).unwrap_or_default();
                        first.push_back(*begin);
                        first.extend(kept);
                    }
                    Vec::new()
                }
                Raw::AnsweredOutside { turn_id, tool_use_id, content, done } => {
                    prompts.answered_elsewhere(&tool_use_id);
                    let reply = Reply::Tool { turn_id, tool_use_id, content, is_error: false };
                    let finished = finished_call(&reply);
                    let delivered = self.deliver(reply);
                    let taken = delivered.is_ok();
                    // Fails only when the watcher stopped waiting.
                    let _ = done.send(delivered);
                    // As for a card answered here: the engine reports no result.
                    finished.filter(|_| taken).map_or_else(Vec::new, |event| {
                        live.handle("agent_event", &event, epoch_ms())
                    })
                }
                Raw::Drop { turn_id } => {
                    held.remove(&turn_id);
                    self.refuse(prompts.refuse(|turn, _| turn == turn_id));
                    Vec::new()
                }
                Raw::Event { channel, payload } => {
                    let turn_id = turn_of(&payload).unwrap_or_default().to_string();
                    let chat_id = live.chat_of(&turn_id);
                    if let Some(chat) = chat_id.as_deref().filter(|_| channel == "agent_event") {
                        if let Some(reading) = context::live(chat, &payload) {
                            self.listeners.send(context::EVENT, &reading);
                        }
                        if let Some(retry) = retrying(chat, &payload) {
                            self.listeners.send(RETRYING, &retry);
                        }
                    }
                    match channel.as_str() {
                        "agent_permission_request" => match prompts.approval(chat_id, &payload) {
                            // Refused here: the transcript says so.
                            Some(refusal) => {
                                self.refuse([refusal]);
                                live.handle(&channel, &payload, epoch_ms())
                            }
                            None => Vec::new(),
                        },
                        "agent_tool_pending" => {
                            self.refuse(prompts.question(chat_id, &payload));
                            Vec::new()
                        }
                        // The turn ended: its cards close with it.
                        "agent_turn_complete" | "agent_turn_error" => {
                            self.refuse(prompts.refuse(|turn, _| turn == turn_id));
                            live.handle(&channel, &payload, epoch_ms())
                        }
                        _ => live.handle(&channel, &payload, epoch_ms()),
                    }
                }
            };
            // Before the events go: the window reads the pills as the item lands.
            for (chat, item, pills) in live.take_pills() {
                let mut chips = self.chips.lock().unwrap_or_else(|p| p.into_inner());
                chips.entry(chat).or_default().insert(item, pills);
            }
            for event in events {
                for ready in join.push(event, Instant::now()) {
                    // Fails only when the window dropped its receiver.
                    let _ = self.out.try_send(ready);
                }
            }
        }
    }
}
