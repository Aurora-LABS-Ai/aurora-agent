//! Engine events, as the lights need them.
//!
//! Every named event either host sends passes `host_events::observe`; this
//! turns the few the lights react to into a [`Signal`] and ignores the rest
//! cheaply (the streaming `agent_event` arrives up to ~60 times a second per
//! turn). Payload shapes: `AgentEventEnvelope` (`turn_id`, snake_case),
//! `TurnCompletion` / the error payload / `ToolBridgeRequest` /
//! `PermissionRequestPayload` (camelCase `turnId`).

use serde_json::Value;

/// The tool whose long runs count as "a command finished".
const COMMAND_TOOLS: [&str; 1] = ["shell_execute"];
/// The bridged tool that is the agent asking the reader something.
const QUESTION_TOOL: &str = "ask_question";

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    /// The user pressed Stop: not a failure, and not a finish worth a glow.
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// Something happened inside a running turn (it is alive).
    TurnActive { turn: String },
    TurnEnded { turn: String, outcome: Outcome },
    /// The agent waits for the reader (a question or an approval).
    NeedsYou { turn: String, tool_use: String },
    /// A tool started; the lights time command tools.
    ToolStarted { turn: String, tool_use: String, name: String },
    /// A tool finished (clears a needs-you on the same call).
    ToolFinished { turn: String, tool_use: String, name: String, failed: bool },
    /// Characters of reply text that just arrived.
    Text { chars: usize },
}

fn turn_of(payload: &Value) -> Option<String> {
    payload
        .get("turnId")
        .or_else(|| payload.get("turn_id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// Whether the lights care about `event` at all, before its payload is
/// copied. Called on every event either host sends.
pub fn is_interesting(event: &str) -> bool {
    matches!(
        event,
        "agent_event"
            | "agent_turn_complete"
            | "agent_turn_error"
            | "agent_tool_pending"
            | "agent_permission_request"
    )
}

pub fn parse(event: &str, payload: &Value) -> Vec<Signal> {
    let Some(turn) = turn_of(payload) else {
        return Vec::new();
    };
    match event {
        "agent_turn_complete" => vec![Signal::TurnEnded { turn, outcome: Outcome::Completed }],
        "agent_turn_error" => {
            let error = payload.get("error").and_then(Value::as_str).unwrap_or_default();
            // The user pressing Stop arrives as the literal "cancelled". A
            // turn they stopped did not fail.
            let outcome = if error.trim() == "cancelled" { Outcome::Cancelled } else { Outcome::Failed };
            vec![Signal::TurnEnded { turn, outcome }]
        }
        "agent_permission_request" => vec![Signal::NeedsYou { tool_use: text(payload, "toolUseId"), turn }],
        "agent_tool_pending" => {
            if text(payload, "name") == QUESTION_TOOL {
                vec![Signal::NeedsYou { tool_use: text(payload, "toolUseId"), turn }]
            } else {
                Vec::new()
            }
        }
        "agent_event" => {
            let Some(inner) = payload.get("event") else {
                return Vec::new();
            };
            let mut out = vec![Signal::TurnActive { turn: turn.clone() }];
            match inner.get("type").and_then(Value::as_str).unwrap_or_default() {
                "text_delta" => {
                    let chars = inner.get("delta").and_then(Value::as_str).map_or(0, |d| d.chars().count());
                    out.push(Signal::Text { chars });
                }
                "tool_execution_start" => {
                    let name = text(inner, "name");
                    out.push(Signal::ToolStarted { turn, tool_use: text(inner, "id"), name });
                }
                "tool_execution_result" => {
                    let failed = inner.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                    out.push(Signal::ToolFinished { turn, tool_use: text(inner, "id"), name: text(inner, "name"), failed });
                }
                _ => {}
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Whether a finished tool is one whose long runs light up as a command.
pub fn is_command_tool(name: &str) -> bool {
    COMMAND_TOOLS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_completed_turn_and_a_cancelled_one_are_not_failures() {
        assert_eq!(
            parse("agent_turn_complete", &json!({"turnId": "t", "stopReason": "end_turn"})),
            vec![Signal::TurnEnded { turn: "t".into(), outcome: Outcome::Completed }]
        );
        assert_eq!(
            parse("agent_turn_error", &json!({"turnId": "t", "error": "cancelled"})),
            vec![Signal::TurnEnded { turn: "t".into(), outcome: Outcome::Cancelled }]
        );
        assert_eq!(
            parse("agent_turn_error", &json!({"turnId": "t", "error": "HTTP 500"})),
            vec![Signal::TurnEnded { turn: "t".into(), outcome: Outcome::Failed }]
        );
    }

    #[test]
    fn a_question_or_an_approval_needs_the_reader() {
        assert_eq!(
            parse("agent_tool_pending", &json!({"turnId": "t", "toolUseId": "c1", "name": "ask_question", "input": {}})),
            vec![Signal::NeedsYou { turn: "t".into(), tool_use: "c1".into() }]
        );
        assert!(parse("agent_tool_pending", &json!({"turnId": "t", "toolUseId": "c1", "name": "mcp_x_y"})).is_empty());
        assert_eq!(
            parse("agent_permission_request", &json!({"turnId": "t", "toolUseId": "c2", "toolName": "shell_execute"})),
            vec![Signal::NeedsYou { turn: "t".into(), tool_use: "c2".into() }]
        );
    }

    #[test]
    fn streaming_events_keep_the_turn_alive_and_carry_tools_and_text() {
        let started = json!({"turn_id": "t", "seq": 4, "event": {"type": "tool_execution_start", "id": "c", "name": "shell_execute", "input": {}}});
        assert_eq!(
            parse("agent_event", &started),
            vec![
                Signal::TurnActive { turn: "t".into() },
                Signal::ToolStarted { turn: "t".into(), tool_use: "c".into(), name: "shell_execute".into() },
            ]
        );
        let finished = json!({"turn_id": "t", "seq": 5, "event": {"type": "tool_execution_result", "id": "c", "name": "shell_execute", "input": {}, "content": "", "is_error": true}});
        assert_eq!(
            parse("agent_event", &finished)[1],
            Signal::ToolFinished { turn: "t".into(), tool_use: "c".into(), name: "shell_execute".into(), failed: true }
        );
        let text = json!({"turn_id": "t", "seq": 6, "event": {"type": "text_delta", "delta": "héllo"}});
        assert_eq!(parse("agent_event", &text)[1], Signal::Text { chars: 5 });
    }

    #[test]
    fn other_events_and_payloads_without_a_turn_are_ignored() {
        assert!(!is_interesting("usage-updated"));
        assert!(parse("agent_turn_complete", &json!({})).is_empty());
        assert!(parse("mcp_servers_changed", &json!({"turnId": "t"})).is_empty());
    }
}
