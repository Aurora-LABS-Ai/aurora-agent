//! Every call this package makes to the engine, under today's names.

use std::sync::Arc;

use aurora_host::Host;
use serde_json::{json, Value};

use crate::model::{CommandCheck, Server, ServerConfig};

pub(crate) const SERVERS_CHANGED: &str = "mcp_servers_changed";

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value)
        .map_err(|error| format!("The engine's answer was not understood: {error}"))
}

/// What the engine last pushed or answered for a list of servers.
pub(crate) fn servers_from(value: Value) -> Result<Vec<Server>, String> {
    parse(value)
}

pub(crate) async fn list_servers(host: Arc<dyn Host>, reread: bool) -> Result<Vec<Server>, String> {
    let name = if reread {
        "mcp_load_servers"
    } else {
        "mcp_get_servers"
    };
    servers_from(host.call(name, Value::Null).await?)
}

pub(crate) async fn set_workspace(
    host: Arc<dyn Host>,
    root: Option<String>,
) -> Result<Vec<Server>, String> {
    servers_from(
        host.call("mcp_set_workspace", json!({ "root": root }))
            .await?,
    )
}

pub(crate) async fn config_path(host: Arc<dyn Host>) -> Result<String, String> {
    parse(host.call("mcp_get_config_path", Value::Null).await?)
}

pub(crate) async fn check_command(
    host: Arc<dyn Host>,
    command: String,
) -> Result<CommandCheck, String> {
    parse(
        host.call("mcp_check_command", json!({ "command": command }))
            .await?,
    )
}

/// What can be asked about one server by its id.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Connect,
    Disconnect,
    Restart,
    Enable(bool),
    Update(Box<ServerConfig>),
    Remove,
}

impl Action {
    /// Finishes "Could not … this server: ".
    pub fn verb(&self) -> &'static str {
        match self {
            Action::Connect => "connect",
            Action::Disconnect => "disconnect",
            Action::Restart => "restart",
            Action::Enable(true) => "turn on",
            Action::Enable(false) => "turn off",
            Action::Update(_) => "save",
            Action::Remove => "remove",
        }
    }
}

pub(crate) async fn act(host: Arc<dyn Host>, id: String, action: Action) -> Result<(), String> {
    let (name, args) = match action {
        Action::Connect => ("mcp_connect_server", json!({ "id": id })),
        Action::Disconnect => ("mcp_disconnect_server", json!({ "id": id })),
        Action::Restart => ("mcp_restart_server", json!({ "id": id })),
        Action::Enable(on) => ("mcp_toggle_server", json!({ "id": id, "enabled": on })),
        Action::Update(config) => ("mcp_update_server", json!({ "config": config })),
        Action::Remove => ("mcp_remove_server", json!({ "id": id })),
    };
    host.call(name, args).await.map(|_| ())
}

pub(crate) async fn add_server(host: Arc<dyn Host>, config: ServerConfig) -> Result<(), String> {
    host.call("mcp_add_server", json!({ "config": config }))
        .await
        .map(|_| ())
}

pub(crate) async fn skill_catalog(
    host: Arc<dyn Host>,
    root: Option<String>,
) -> Result<Value, String> {
    host.call("native_prompt_catalog", json!({ "root": root }))
        .await
}

pub(crate) async fn global_skills_path(host: Arc<dyn Host>) -> Result<Option<String>, String> {
    parse(host.call("get_global_skills_path", Value::Null).await?)
}

pub(crate) async fn read_file(host: Arc<dyn Host>, path: String) -> Result<String, String> {
    parse(
        host.call("read_file_content", json!({ "path": path }))
            .await?,
    )
}

pub(crate) async fn app_settings(host: Arc<dyn Host>) -> Result<Value, String> {
    host.call("get_app_settings", Value::Null).await
}

/// Removes a file, or a folder and what is in it.
pub(crate) async fn delete_path(host: Arc<dyn Host>, path: String) -> Result<(), String> {
    host.call("delete_path", json!({ "path": path }))
        .await
        .map(|_| ())
}

/// Saves only the named key.
pub(crate) async fn save_setting(
    host: Arc<dyn Host>,
    key: &str,
    value: Value,
) -> Result<(), String> {
    host.call(
        "save_app_settings_entries",
        json!({ "entries": [[key, value]] }),
    )
    .await
    .map(|_| ())
}
