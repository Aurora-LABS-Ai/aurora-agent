//! An agent's saved conversation, read once: the lines the messages and the
//! tail are built from, and the transcript its own tab shows.
use super::model::{string, Agent};
use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};

/// One thing that happened in the agent's conversation, oldest first.
pub enum Line {
    /// The main agent spoke: the brief, or a later message.
    Main {
        id: String,
        at: i64,
        text: String,
    },
    Thought {
        id: String,
        text: String,
    },
    Said {
        id: String,
        text: String,
    },
    Call {
        id: String,
        at: i64,
        name: String,
        args: Value,
        result: Option<String>,
    },
}

#[derive(Deserialize)]
struct Saved {
    messages: Vec<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    role: String,
    content: String,
    timestamp: Option<String>,
    thinking: Option<String>,
    tool_calls: Option<Vec<Call>>,
    timeline: Option<Value>,
}

#[derive(Deserialize)]
struct Call {
    id: String,
    name: String,
    arguments: String,
    result: Option<String>,
}

pub fn tool_item(
    id: String,
    name: String,
    args: String,
    result: Option<String>,
    failed: bool,
) -> Item {
    let status = if failed {
        ToolStatus::Failed
    } else if result.is_some() {
        ToolStatus::Done
    } else {
        ToolStatus::Running
    };
    let content = result.map(Arc::<str>::from);
    let call = ToolCall {
        tool: name.clone(),
        args: args.into(),
        args_complete: true,
        result: content.clone(),
        error: if failed { content } else { None },
        ..Default::default()
    };
    Item::Tool {
        id,
        name,
        summary: String::new(),
        status,
        call: Arc::new(call),
    }
}

pub fn decode(value: Value, agent: &Agent) -> Result<(Vec<Line>, Transcript), String> {
    if value.is_null() {
        return Err("This agent’s transcript could not be found.".into());
    }
    let saved: Saved = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let (mut lines, mut items, mut calls) = (Vec::new(), Vec::new(), HashSet::new());
    for m in saved.messages {
        let at = m
            .timestamp
            .and_then(|s| {
                time::OffsetDateTime::parse(&s, &time::format_description::well_known::Rfc3339).ok()
            })
            .map(|d| (d.unix_timestamp_nanos() / 1_000_000) as i64)
            .unwrap_or(agent.started_at_ms);
        if m.role == "user" {
            lines.push(Line::Main {
                id: m.id.clone(),
                at,
                text: m.content.clone(),
            });
            items.push(Item::User {
                id: m.id,
                text: m.content,
                started_at: Some(at),
                ended_at: None,
                pictures: vec![],
            });
            continue;
        }
        if m.role != "assistant" {
            continue;
        }
        for event in m
            .timeline
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if event["kind"] == "user_injection" {
                lines.push(Line::Main {
                    id: string(event, "id").into(),
                    at,
                    text: string(event, "text").into(),
                });
            }
        }
        if let Some(thought) = m.thinking.filter(|s| !s.is_empty()) {
            let id = format!("{}-thought", m.id);
            lines.push(Line::Thought {
                id: id.clone(),
                text: thought.clone(),
            });
            items.push(Item::Thinking {
                id,
                text: thought,
                started_at: None,
                duration_ms: None,
            });
        }
        if !m.content.trim().is_empty() {
            lines.push(Line::Said {
                id: m.id.clone(),
                text: m.content.clone(),
            });
            items.push(Item::Assistant {
                id: m.id,
                markdown: m.content,
            });
        }
        for c in m.tool_calls.unwrap_or_default() {
            if !calls.insert(c.id.clone()) {
                continue;
            }
            let args = serde_json::from_str(&c.arguments).unwrap_or(Value::Null);
            lines.push(Line::Call {
                id: c.id.clone(),
                at,
                name: c.name.clone(),
                args,
                result: c.result.clone(),
            });
            items.push(tool_item(c.id, c.name, c.arguments, c.result, false));
        }
    }
    let transcript = Transcript {
        chat_id: agent.agent_id.clone(),
        title: agent.label().into(),
        items,
    };
    Ok((lines, transcript))
}
