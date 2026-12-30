//! The engine's events about the agent's file edits, handed to the open files
//! they are about. Port of `bridge/agent-file-sync.ts` and the live preview.

use aurora_host::Value;
use gpui_kit::*;

use super::Editors;
use crate::document::Document;
use crate::partial;

pub(super) const EVENTS: [&str; 4] = [
    "agent_event",
    "agent_file_changed",
    "agent_turn_complete",
    "agent_turn_error",
];

fn field<'a>(value: &'a Value, snake: &str, camel: &str) -> &'a str {
    value
        .get(snake)
        .or_else(|| value.get(camel))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

impl Editors {
    pub(super) fn heard(
        &mut self,
        name: &str,
        payload: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match name {
            "agent_event" => self.agent_event(payload, window, cx),
            "agent_file_changed" => {
                if let Some(document) = self.named(field(payload, "path", "path")) {
                    document.update(cx, |document, cx| document.agent_wrote(window, cx));
                }
            }
            _ => self.turn_over(field(payload, "turn_id", "turnId"), cx),
        }
    }

    /// The open file a tool means: its path may be relative to the project.
    fn named(&self, path: &str) -> Option<Entity<Document>> {
        let absolute = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
        match &self.root {
            Some(root) if !absolute => self.find(&format!("{root}/{path}")),
            _ if path.is_empty() => None,
            _ => self.find(path),
        }
    }

    fn turn_over(&mut self, turn: &str, cx: &mut Context<Self>) {
        for open in &self.open {
            open.document
                .update(cx, |document, cx| document.agent_stopped(turn, cx));
        }
    }

    fn agent_event(&mut self, envelope: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let turn = field(envelope, "turn_id", "turnId");
        let Some(event) = envelope.get("event") else {
            return;
        };
        let kind = field(event, "type", "type");
        match kind {
            "tool_use_delta" | "tool_use" | "tool_execution_start" => {
                let name = field(event, "name", "name");
                if !matches!(name, "file_write" | "file_edit") {
                    return;
                }
                // Still being written (text), or whole (an object).
                let arguments = match event.get("arguments").and_then(Value::as_str) {
                    Some(raw) => raw.to_string(),
                    None => event.get("input").map(Value::to_string).unwrap_or_default(),
                };
                let Some(document) = partial::path(&arguments).and_then(|p| self.named(&p)) else {
                    return;
                };
                let tool = field(event, "id", "id");
                document.update(cx, |document, cx| {
                    document.agent_writing(turn, tool, name, &arguments, window, cx)
                });
            }
            "tool_execution_result" => {
                let tool = field(event, "id", "id");
                let failed = event.get("is_error").and_then(Value::as_bool) == Some(true);
                for open in &self.open {
                    open.document
                        .update(cx, |document, cx| document.agent_finished(tool, failed, cx));
                }
            }
            "partial_reply_discarded" | "error" => self.turn_over(turn, cx),
            _ => {}
        }
    }

    /// Start listening. Held by the store for as long as it lives.
    pub(super) fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Task<()>> {
        EVENTS
            .into_iter()
            .map(|name| {
                let events = self.host.events(name);
                cx.spawn_in(window, async move |this, cx| {
                    while let Ok(payload) = events.recv().await {
                        if this
                            .update_in(cx, |this, window, cx| this.heard(name, &payload, window, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
            })
            .collect()
    }
}
