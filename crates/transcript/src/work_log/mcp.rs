//! The MCP server lane (today's `McpServerLane.tsx`): a run of calls to ONE
//! server, named once in a header with a hairline, one line per call under it.
//! The code that ran is not Aurora's, so a line says what came back, and the
//! opened step says where the call went.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::model::Call;

/// What the window knows about a server it has in its list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpServer {
    /// The id inside the tool name `mcp_{id}_{tool}`.
    pub id: String,
    pub name: String,
    /// Reached over the network (`sse`, `http`) rather than started here.
    pub remote: bool,
    pub auto_approve: bool,
    /// Its tools' own names: a word they all start with is left out of a line.
    pub tools: Vec<String>,
}

/// The server a tool name belongs to, and the tool's own name there. Ids and
/// tool names may both hold `_`, so only the server list can split them.
fn split<'a>(tool: &'a str, servers: &'a [McpServer]) -> Option<(&'a McpServer, &'a str)> {
    let rest = tool.strip_prefix("mcp_")?;
    servers
        .iter()
        .filter_map(|server| {
            let own = rest.strip_prefix(server.id.as_str())?.strip_prefix('_')?;
            Some((server, own))
        })
        .max_by_key(|(server, _)| server.id.len())
}

/// Calls with the same key are one lane. `None` for a call that is not MCP.
pub(crate) fn key(tool: &str, servers: &[McpServer]) -> Option<String> {
    if !tool.starts_with("mcp_") {
        return None;
    }
    // A server not in the list: only calls of the very same tool can be told
    // to be one server's.
    Some(split(tool, servers).map_or_else(|| tool.to_string(), |(server, _)| server.id.clone()))
}

/// The operation as words: "Execute SQL".
pub(crate) fn operation(tool: &str, servers: &[McpServer]) -> String {
    let Some((server, own)) = split(tool, servers) else {
        // Nobody to ask where the server's name ends: the name as it is.
        return tool.strip_prefix("mcp_").unwrap_or(tool).to_string();
    };
    let words = |name: &str| -> Vec<String> {
        name.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let mut parts = words(own);
    if parts.is_empty() {
        return own.to_string();
    }
    // `pg_query`, `pg_tables`: the word every tool of the server starts with.
    let shared = server.tools.len() > 1
        && server
            .tools
            .iter()
            .all(|t| words(t).first() == parts.first());
    if shared && parts.len() > 1 {
        parts.remove(0);
    }
    parts
        .iter()
        .enumerate()
        .map(|(i, word)| match word.as_str() {
            "api" | "aws" | "cli" | "css" | "db" | "dns" | "dom" | "html" | "http" | "https"
            | "id" | "ip" | "json" | "os" | "pdf" | "sql" | "ui" | "url" | "ssh" | "xml" => {
                word.to_uppercase()
            }
            _ if i == 0 => capital(word),
            _ => word.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A field that files a result rather than reports it: handles, addresses,
/// clocks, paging.
fn bookkeeping(key: &str) -> bool {
    key.ends_with("Id")
        || key.ends_with("Url")
        || key.ends_with("At")
        || key.split('_').any(|part| {
            matches!(
                part,
                "id" | "ids"
                    | "uuid"
                    | "url"
                    | "uri"
                    | "href"
                    | "at"
                    | "expires"
                    | "expiry"
                    | "ttl"
                    | "offset"
                    | "limit"
                    | "cursor"
                    | "token"
                    | "etag"
            )
        })
}

/// A hash, a uuid, an address or a timestamp is a reference, not a fact.
fn reference(value: &str) -> bool {
    let value = value.trim();
    let hex = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit());
    let uuid = value.len() == 36
        && value.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && value.split('-').all(hex);
    let dated = value.len() > 10
        && value.as_bytes()[10] == b'T'
        && value.bytes().take(10).filter(u8::is_ascii_digit).count() == 8;
    (value.len() >= 16 && hex(value))
        || uuid
        || dated
        || (value.contains("://") && !value.contains(char::is_whitespace))
}

/// The longest string that still reads as a fact on one line.
const OUTCOME_STRING_MAX: usize = 40;

/// What happened, from what came back and nothing else: a JSON object answers
/// with its own flat fields, anything else with what it is and how much.
pub(crate) fn outcome(call: &Call) -> String {
    let result = call.result.as_deref().or(call.error.as_deref());
    let text = result.unwrap_or_default().trim();
    if text.is_empty() {
        return if call.failed { "Failed".into() } else { String::new() };
    }
    // What the call sent is never handed back as its answer.
    let sent: Vec<String> = serde_json::from_str::<Value>(&call.args)
        .ok()
        .and_then(|v| v.as_object().map(|o| o.values().filter_map(scalar).collect()))
        .unwrap_or_default();
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(fields)) => {
            let mut parts = Vec::new();
            for (key, value) in &fields {
                if parts.len() == 3 {
                    break;
                }
                let Some(said) = scalar(value) else { continue };
                if bookkeeping(key)
                    || said.chars().count() > OUTCOME_STRING_MAX
                    || reference(&said)
                    || sent.contains(&said)
                {
                    continue;
                }
                match value {
                    // The FIELD is the fact ("ok").
                    Value::Bool(true) => parts.push(key.clone()),
                    Value::Bool(false) => {}
                    Value::Number(n) if key.ends_with("_ms") || key.ends_with("Ms") => {
                        parts.push(format!("{:.0} ms", n.as_f64().unwrap_or_default()));
                    }
                    Value::Number(n) => parts.push(format!("{n} {}", key.replace('_', " "))),
                    _ => parts.push(said),
                }
            }
            parts.join(" \u{00b7} ")
        }
        Ok(Value::Array(items)) => {
            let unit = if items.len() == 1 { "item" } else { "items" };
            format!("{} {unit}", items.len())
        }
        _ => {
            let lines = text.lines().count();
            if lines > 1 {
                let size = if text.len() >= 1024 {
                    format!("{:.1} KB", text.len() as f64 / 1024.0)
                } else {
                    format!("{} B", text.len())
                };
                format!("text \u{00b7} {lines} lines \u{00b7} {size}")
            } else {
                text.chars().take(80).collect()
            }
        }
    }
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The server's name, or "MCP server" when the list does not have it.
pub(crate) fn server_name<'a>(tool: &'a str, servers: &'a [McpServer]) -> &'a str {
    split(tool, servers).map_or("MCP server", |(server, _)| server.name.as_str())
}

/// Where the calls went. Empty while the window has given no list: saying
/// "no longer connected" then would be a guess.
pub(crate) fn transport(tool: &str, servers: &[McpServer]) -> &'static str {
    match split(tool, servers) {
        _ if servers.is_empty() => "",
        Some((server, _)) if server.remote => "remote, left this machine",
        Some(_) => "stdio, on this machine",
        None => "server no longer connected",
    }
}

/// "Sent to postgres · stdio, on this machine", under an opened call.
pub(crate) fn delivery(tool: &str, servers: &[McpServer]) -> String {
    let mut words = format!("Sent to {}", server_name(tool, servers));
    for more in [
        transport(tool, servers),
        match split(tool, servers) {
            Some((server, _)) if server.auto_approve => "ran on auto-approve",
            _ => "",
        },
    ] {
        if !more.is_empty() {
            words.push_str(" \u{00b7} ");
            words.push_str(more);
        }
    }
    words
}

/// Two letters for the server's tile.
pub(crate) fn initials(tool: &str, servers: &[McpServer]) -> String {
    let name = split(tool, servers).map_or("MC", |(server, _)| server.name.as_str());
    let word = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| !w.is_empty())
        .unwrap_or("MC");
    word.chars().take(2).collect::<String>().to_uppercase()
}

/// The server's mark. A hairline in the warning colour says it is remote.
pub(crate) fn tile(initials: String, remote: bool, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .size(theme::icon::LG)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius.sm)
        .border(theme::stroke::HAIRLINE)
        .border_color(if remote { t.color.warning_line } else { t.color.border })
        .text_role(Role::Label, cx)
        .font_weight(t.roles.get(Role::Section).weight)
        .text_color(t.color.text)
        .child(initials)
}

pub(crate) fn remote(tool: &str, servers: &[McpServer]) -> bool {
    split(tool, servers).is_some_and(|(server, _)| server.remote)
}

/// The lane's header: tile, name, a hairline, then what belongs to the
/// connection rather than to one call.
pub(crate) fn header(calls: &[Call], servers: &[McpServer], width: Pixels, cx: &App) -> Div {
    let t = theme::get(cx);
    let tool = calls[0].tool.as_str();
    let count = format!(
        "{} {}",
        calls.len(),
        if calls.len() == 1 { "call" } else { "calls" }
    );
    let total: i64 = calls
        .iter()
        .filter_map(|c| Some(c.ended_ms? - c.started_ms?))
        .sum();
    let meta = [
        transport(tool, servers).to_string(),
        count,
        if total >= 500 { super::header::worked(total) } else { String::new() },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" \u{00b7} ");
    div()
        .w(width)
        .flex()
        .items_center()
        .gap(t.space.s2)
        .px(t.space.s2)
        .py(t.space.s1)
        .child(tile(initials(tool, servers), remote(tool, servers), cx))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_role(Role::Name, cx)
                .font_weight(t.roles.get(Role::Section).weight)
                .child(server_name(tool, servers).to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(t.space.s2h)
                .h(theme::stroke::HAIRLINE)
                .bg(t.color.border),
        )
        .when(!meta.is_empty(), |this| {
            this.child(
                div()
                    .flex_none()
                    .text_role(Role::Label, cx)
                    .text_color(t.color.text_subtle)
                    .child(meta),
            )
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    // Named, not `*`: gpui's glob brings its own `test`.
    use super::{delivery, initials, key, operation, outcome, transport, Call, McpServer};

    fn server() -> McpServer {
        McpServer {
            id: "aurora_pg".into(),
            name: "postgres".into(),
            tools: vec!["pg_execute_sql".into(), "pg_list".into()],
            ..McpServer::default()
        }
    }

    fn call(result: &str) -> Call {
        Call {
            id: "c".into(),
            tool: "mcp_aurora_pg_pg_execute_sql".into(),
            label: "MCP".into(),
            summary: String::new(),
            args: Arc::from(r#"{"sql":"grant select"}"#),
            args_complete: true,
            output: Arc::from(""),
            result: Some(Arc::from(result)),
            error: None,
            failed: false,
            running: false,
            started_ms: None,
            ended_ms: None,
        }
    }

    #[test]
    fn a_line_names_the_operation_and_what_came_back() {
        let servers = [server()];
        let done = call(
            r#"{"ok":true,"command_tag":"GRANT","fetch_id":"ab","sql":"grant select","execution_time_ms":522.4}"#,
        );
        assert_eq!(operation(&done.tool, &servers), "Execute SQL");
        assert_eq!(outcome(&done), "ok \u{00b7} GRANT \u{00b7} 522 ms");
        assert_eq!(outcome(&call("[1,2]")), "2 items");
        assert_eq!(initials(&done.tool, &servers), "PO");
        assert_eq!(
            delivery(&done.tool, &servers),
            "Sent to postgres \u{00b7} stdio, on this machine"
        );
    }

    #[test]
    fn without_the_list_nothing_is_made_up() {
        let tool = "mcp_aurora_pg_pg_execute_sql";
        assert_eq!(operation(tool, &[]), "aurora_pg_pg_execute_sql");
        assert_eq!(key(tool, &[]).as_deref(), Some(tool));
        assert_eq!(transport(tool, &[]), "");
        assert_eq!(delivery(tool, &[]), "Sent to MCP server");
        assert_eq!(key("file_read", &[]), None);
    }
}
