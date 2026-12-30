//! A saved chat, as `thread_load` hands it to the window, as items.
//!
//! Ids are positional, `t{turn}-{n}`, counted as `live.rs` counts them.
//! Times come from what is saved: message timestamps, a thought's saved
//! duration, a request's span. The engine saves no times per tool call.

use std::collections::HashMap;

use aurora_chat_model::{EventKind, Item};
use aurora_lib::native::Message;
use serde_json::Value;

use crate::card::{self, Outcome};
use crate::pictures;
use crate::tool_text;

/// Whether a saved message starts a turn.
pub fn starts_turn(message: &Message) -> bool {
    matches!(message.role.as_str(), "user" | "process" | "agent_report")
}

pub fn item_id(item: &Item) -> &str {
    match item {
        Item::User { id, .. }
        | Item::Assistant { id, .. }
        | Item::Thinking { id, .. }
        | Item::Tool { id, .. }
        | Item::Event { id, .. }
        | Item::Request { id, .. } => id,
    }
}

/// A small mark on a sent message: a `/` pill or a picked page element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pill {
    /// `skill`, `rule`, `mcp`, `image` or `element`.
    pub kind: String,
    pub title: String,
    /// The `@element:N` token the element stands at in the words.
    pub marker: Option<String>,
    /// What hovering it says.
    pub hint: Option<String>,
}

/// How much of an element's text its pill shows (`selectedElementPill`).
const ELEMENT_WORDS: usize = 24;

/// The `/` pills of a message, those the chat draws.
pub fn slash_pills<'a>(chips: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Pill> {
    chips
        .into_iter()
        .filter(|(kind, _)| matches!(*kind, "skill" | "rule" | "mcp" | "image"))
        .map(|(kind, title)| Pill {
            kind: kind.to_string(),
            title: title.to_string(),
            marker: None,
            hint: None,
        })
        .collect()
}

/// One picked element as today's pill: `<tag>` and the start of its text.
pub fn element_pill(
    index: i64,
    tag: &str,
    text: Option<&str>,
    component: Option<&str>,
    path: Option<&str>,
    selector: &str,
    url: Option<&str>,
) -> Pill {
    let words: String = text.unwrap_or_default().trim().chars().take(ELEMENT_WORDS).collect();
    let hint = [
        Some(format!("<{tag}>")),
        component.map(|component| format!("component: {component}")),
        path.map(|path| format!("in: {path}")),
        Some(format!("selector: {selector}")),
        url.map(|url| format!("url: {url}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n");
    Pill {
        kind: "element".into(),
        title: format!("<{tag}> {words}").trim_end().to_string(),
        marker: Some(format!("@element:{index}")),
        hint: Some(hint),
    }
}

/// The pills of a message typed while a reply ran, from the chips as they were
/// queued (`elementPill`, `cmdPill`): an element stands at `@element:{path}`
/// and says its selector on hover.
pub fn injected_pills(chips: &Value) -> Vec<Pill> {
    let chips = chips.as_array().map_or(&[][..], Vec::as_slice);
    let word = |chip: &Value, key: &str| chip[key].as_str().unwrap_or_default().to_string();
    let mut pills = slash_pills(
        chips
            .iter()
            .map(|chip| (chip["kind"].as_str().unwrap_or_default(), chip["title"].as_str().unwrap_or_default())),
    );
    pills.extend(chips.iter().filter(|chip| chip["kind"] == "element").map(|chip| {
        let (value, path) = (word(chip, "value"), word(chip, "path"));
        Pill {
            kind: "element".into(),
            title: word(chip, "title"),
            marker: (!path.is_empty()).then(|| format!("@element:{path}")),
            hint: (!value.is_empty()).then(|| format!("selector: {value}")),
        }
    }));
    pills
}

/// The pills of the messages typed during a reply, matched to their items: both
/// are in saved order.
fn injected(messages: &[Message]) -> Vec<(String, Vec<Pill>)> {
    let ids = items(messages).into_iter().filter_map(|item| match item {
        Item::User { id, .. } if !id.ends_with("-user") => Some(id),
        _ => None,
    });
    let chips = messages
        .iter()
        .flat_map(entries)
        .filter(|entry| entry["kind"] == "user_injection")
        .map(|entry| injected_pills(&entry["chips"]));
    ids.zip(chips).filter(|(_, pills)| !pills.is_empty()).collect()
}

/// What each of the person's messages carries, by item id.
pub fn pills(messages: &[Message]) -> HashMap<String, Vec<Pill>> {
    let mut all: HashMap<String, Vec<Pill>> = messages
        .iter()
        .filter(|message| starts_turn(message))
        .enumerate()
        .filter(|(_, message)| message.role == "user")
        .filter_map(|(turn, message)| {
            let mut pills = slash_pills(
                message
                    .attached_prompt_chips
                    .iter()
                    .flatten()
                    .map(|chip| (chip.kind.as_str(), chip.title.as_str())),
            );
            pills.extend(message.attached_selected_elements.iter().flatten().map(|e| {
                element_pill(
                    e.index,
                    &e.tag_name,
                    e.text.as_deref(),
                    e.component.as_deref(),
                    e.path.as_deref(),
                    &e.selector,
                    e.url.as_deref(),
                )
            }));
            (!pills.is_empty()).then(|| (format!("t{turn}-user"), pills))
        })
        .collect();
    all.extend(injected(messages));
    all
}

/// Which of the person's messages the item `item_id` is, counted as
/// `agent_rewind_to_user_message` counts: every saved message that starts a
/// turn is a user message on disk, reports from a process or an agent too.
///
/// `None`, and so no rewind, unless that message is one the person wrote, has
/// the item's own id and still says `text`. A message that arrived in the middle
/// of a reply is not one a rewind can cut at.
pub fn user_ordinal(messages: &[Message], item_id: &str, text: &str) -> Option<usize> {
    messages
        .iter()
        .filter(|message| starts_turn(message))
        .enumerate()
        .find(|(turn, message)| message.role == "user" && format!("t{turn}-user") == item_id)
        .filter(|(_, message)| pictures::split(&message.content).0 == text)
        .map(|(ordinal, _)| ordinal)
}

fn epoch_ms(stamp: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(stamp).ok().map(|t| t.timestamp_millis())
}

#[derive(Default)]
struct Turn {
    number: u32,
    ids: u32,
    events: u32,
}

impl Turn {
    fn next_id(&mut self) -> String {
        self.ids += 1;
        format!("t{}-{}", self.number, self.ids)
    }

    fn event(&mut self, kind: EventKind, title: String, text: &str) -> Item {
        self.events += 1;
        Item::Event { id: self.next_id(), kind, title, text: text.into() }
    }
}

pub fn items(messages: &[Message]) -> Vec<Item> {
    let mut out = Vec::new();
    let mut turn = Turn::default();
    let mut turns = 0u32;
    // The turn's user item and the newest timestamp since, for its end.
    let mut user_at: Option<usize> = None;
    let mut newest: Option<i64> = None;
    let end_turn = |out: &mut Vec<Item>, user_at: Option<usize>, newest: Option<i64>| {
        if let Some(Item::User { ended_at, .. }) = user_at.and_then(|at| out.get_mut(at)) {
            *ended_at = newest;
        }
    };
    for message in messages {
        if starts_turn(message) {
            end_turn(&mut out, user_at.take(), newest.take());
            turn = Turn { number: turns, ..Turn::default() };
            turns += 1;
        }
        newest = epoch_ms(&message.timestamp).or(newest);
        match message.role.as_str() {
            "user" => {
                let (text, pictures) = pictures::split(&message.content);
                let id = format!("t{}-user", turn.number);
                user_at = Some(out.len());
                out.push(Item::User { id, text, started_at: newest, ended_at: None, pictures });
            }
            "assistant" => assistant(message, &mut turn, &mut out),
            "process" => {
                let title = tool_text::one_line(&message.content);
                out.push(turn.event(EventKind::BackgroundEnded, title, &message.content));
            }
            "agent_report" => timeline(message, &mut turn, &mut out),
            "notice" => {
                let title = tool_text::one_line(&message.content);
                out.push(turn.event(EventKind::Notice, title, &message.content));
            }
            "compaction" => {
                let facts: Value = serde_json::from_str(&message.content).unwrap_or(Value::Null);
                let k = |key: &str| facts[key].as_u64().unwrap_or(0) / 1_000;
                let summary = format!("{}k → {}k tokens", k("beforeTokens"), k("afterTokens"));
                out.push(turn.event(EventKind::Compaction, "Context summarised".into(), &summary));
            }
            _ => {}
        }
    }
    end_turn(&mut out, user_at, newest);
    out
}

fn entries(message: &Message) -> &[Value] {
    message.timeline.as_ref().and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Entries that arrived between requests rather than from the model.
fn is_between(entry: &Value) -> bool {
    matches!(entry["kind"].as_str(), Some("user_injection" | "process_beat" | "agent_report"))
}

/// One reply, its parts in the order they were written, then its request.
fn assistant(message: &Message, turn: &mut Turn, out: &mut Vec<Item>) {
    let all = entries(message);
    // What came in after the model finished is listed after its request.
    let written = all.len() - all.iter().rev().take_while(|e| is_between(e)).count();
    if all.is_empty() {
        unordered(message, turn, out);
    }
    for entry in &all[..written] {
        push(message, entry, turn, out);
    }
    if let Some(usage) = &message.usage {
        out.push(Item::Request {
            id: turn.next_id(),
            events: turn.events,
            output_tokens: usage.output_tokens,
            ms: message.request_ms,
            estimated: usage.estimated == Some(true),
        });
    }
    for entry in &all[written..] {
        push(message, entry, turn, out);
    }
}

fn timeline(message: &Message, turn: &mut Turn, out: &mut Vec<Item>) {
    for entry in entries(message) {
        push(message, entry, turn, out);
    }
}

fn push(message: &Message, entry: &Value, turn: &mut Turn, out: &mut Vec<Item>) {
    let field = |key: &str| entry[key].as_str().unwrap_or_default();
    let text = field("text");
    match field("kind") {
        "thinking" if !text.trim().is_empty() => {
            turn.events += 1;
            out.push(Item::Thinking {
                id: turn.next_id(),
                text: text.to_string(),
                started_at: None,
                duration_ms: entry["durationMs"].as_u64(),
            });
        }
        "content" if !text.trim().is_empty() => {
            turn.events += 1;
            out.push(Item::Assistant { id: turn.next_id(), markdown: text.to_string() });
        }
        "tool" => {
            let calls = message.tool_calls.as_deref().unwrap_or_default();
            if let Some(call) = calls.iter().find(|call| call.id == field("id")) {
                tool(call, turn, out);
                // No call's time is saved; a chapter says how long its work
                // took from the reply it was named in.
                if let Some(Item::Tool { id, call, .. }) = out.last_mut() {
                    if call.tool == "chapter" && *id == field("id") {
                        std::sync::Arc::make_mut(call).started_ms = epoch_ms(&message.timestamp);
                    }
                }
            }
        }
        "user_injection" => {
            turn.events += 1;
            let id = turn.next_id();
            let (text, pictures) = pictures::split(text);
            out.push(Item::User { id, text, started_at: None, ended_at: None, pictures });
        }
        "process_beat" => {
            out.push(turn.event(EventKind::BackgroundEnded, tool_text::one_line(text), text));
        }
        "agent_report" => {
            let name = entry["name"].as_str().unwrap_or("Agent").to_string();
            // The whole report, which the card reads; the one-line summary only
            // where nothing longer was saved.
            let detail = field("detail");
            let body = if detail.is_empty() { field("summary") } else { detail };
            out.push(turn.event(EventKind::AgentReport, name, body));
        }
        "image" => out.push(turn.event(EventKind::Notice, "Picture".into(), field("prompt"))),
        _ => {}
    }
}

/// An old message with no order kept: thought, words, then calls.
fn unordered(message: &Message, turn: &mut Turn, out: &mut Vec<Item>) {
    if let Some(text) = message.thinking.as_deref().filter(|t| !t.trim().is_empty()) {
        turn.events += 1;
        out.push(Item::Thinking {
            id: turn.next_id(),
            text: text.to_string(),
            started_at: None,
            duration_ms: None,
        });
    }
    if !message.content.trim().is_empty() {
        turn.events += 1;
        out.push(Item::Assistant { id: turn.next_id(), markdown: message.content.clone() });
    }
    for call in message.tool_calls.iter().flatten() {
        tool(call, turn, out);
    }
}

fn tool(call: &aurora_lib::native::ToolCall, turn: &mut Turn, out: &mut Vec<Item>) {
    let input: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    if tool_text::is_hidden(&call.name, &input) {
        return;
    }
    let outcome = match call.result.as_deref() {
        Some(result) => match result.strip_prefix("[error] ") {
            Some(error) => Outcome::Done { content: error, is_error: true },
            None => Outcome::Done { content: result, is_error: false },
        },
        None => Outcome::Lost,
    };
    turn.events += 1;
    out.push(card::item(&call.id, &call.name, &input, outcome));
}

#[cfg(test)]
mod tests;
