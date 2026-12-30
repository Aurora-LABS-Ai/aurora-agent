//! The MCP servers' names for the conversation: a run of calls to one server is
//! drawn as its lane, named. Read when the engine is up and again whenever the
//! list changes (a server renamed or switched on while a chat is open).

use aurora_engine_link::EngineLink;
use aurora_host::Host as _;
use aurora_transcript::McpServer;
use gpui_kit::Context;
use serde_json::Value;

use crate::{guarded_host::Guarded, shell::Shell};

/// The servers in what `mcp_get_servers` answers and `mcp_servers_changed`
/// carries: a list of `{ config, tools }`.
fn servers(list: &Value) -> Vec<McpServer> {
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|server| {
            let config = &server["config"];
            let id = word(&config["id"]);
            (!id.is_empty()).then(|| McpServer {
                name: word(&config["name"]),
                id,
                remote: matches!(config["transport"].as_str(), Some("http" | "sse")),
                auto_approve: config["autoApprove"].as_bool().unwrap_or(false),
                tools: server["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|tool| word(&tool["name"]))
                    .collect(),
            })
        })
        .collect()
}

impl Shell {
    pub fn follow_mcp(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let changed = link.events("mcp_servers_changed");
        let host = Guarded::reading(link.clone(), self.options.log_commands);
        cx.spawn(async move |this, cx| loop {
            // The event says only that something changed: the list is read.
            match host.call("mcp_get_servers", Value::Null).await {
                Ok(list) => {
                    let servers = servers(&list);
                    let told = this.update(cx, |this, cx| {
                        this.side_chats.set_mcp(&servers, cx);
                        this.transcript
                            .update(cx, |view, cx| view.set_mcp_servers(servers, cx))
                    });
                    if told.is_err() {
                        break;
                    }
                }
                Err(error) => eprintln!("the MCP servers could not be read: {error}"),
            }
            if changed.recv().await.is_err() {
                break;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_renamed_server_keeps_its_id_and_says_its_new_name() {
        let list = json!([
            {"config": {"id": "s1", "name": "New name", "transport": "http", "autoApprove": true},
             "tools": [{"name": "fetch"}]},
            {"config": {"name": "no id"}},
        ]);
        let servers = servers(&list);
        assert_eq!(servers.len(), 1);
        assert_eq!((servers[0].id.as_str(), servers[0].name.as_str()), ("s1", "New name"));
        assert!(servers[0].remote && servers[0].auto_approve);
        assert_eq!(servers[0].tools, ["fetch"]);
    }
}
