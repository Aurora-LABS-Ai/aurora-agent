//! What the add and edit forms turn into (today's `McpSettings.tsx` parsing).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::model::{Scope, ServerConfig, Transport};
use crate::secrets;

/// The boxes of the form, as typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Typed {
    pub name: String,
    pub transport: Transport,
    pub command: String,
    pub args: String,
    pub url: String,
    pub env: String,
    pub headers: String,
}

impl Typed {
    /// A saved server in the edit form. Nothing secret is put in a box.
    pub fn of(config: &ServerConfig) -> Self {
        Self {
            name: config.name.clone(),
            transport: config.transport,
            command: config.command.clone().unwrap_or_default(),
            args: secrets::mask_args(&config.args).join(" "),
            url: secrets::mask_url(config.url.as_deref().unwrap_or_default()),
            env: secrets::masked_lines(&config.env),
            headers: secrets::masked_lines(&config.headers),
        }
    }

    pub fn complete(&self) -> bool {
        let target = if self.transport == Transport::Stdio {
            &self.command
        } else {
            &self.url
        };
        !self.name.trim().is_empty() && !target.trim().is_empty()
    }

    /// A new server from the boxes.
    pub fn config(&self, scope: Scope) -> ServerConfig {
        let remote = self.transport != Transport::Stdio;
        ServerConfig {
            id: self.name.trim().into(),
            name: self.name.trim().into(),
            transport: self.transport,
            command: (!remote).then(|| self.command.trim().into()),
            args: args(&self.args),
            env: pairs(&self.env),
            url: remote.then(|| self.url.trim().into()),
            headers: if remote {
                pairs(&self.headers)
            } else {
                BTreeMap::new()
            },
            enabled: true,
            auto_approve: true,
            scope,
            ..ServerConfig::default()
        }
    }

    /// `old` with the boxes saved over it. A box left as it was keeps the
    /// saved value exactly, so nothing is lost to masking or re-splitting.
    pub fn over(&self, old: &ServerConfig) -> Result<ServerConfig, String> {
        let before = Typed::of(old);
        let remote = self.transport != Transport::Stdio;
        let mut new = old.clone();
        if !self.name.trim().is_empty() {
            new.name = self.name.trim().into();
        }
        new.transport = self.transport;
        new.command = (!remote).then(|| self.command.trim().into());
        if self.args != before.args {
            new.args = secrets::restore_args(&args(&self.args), &old.args)?;
        }
        new.url = match remote {
            false => None,
            true if self.url == before.url => old.url.clone(),
            true => Some(secrets::restore_url(
                self.url.trim(),
                old.url.as_deref().unwrap_or_default(),
            )?),
        };
        if self.env != before.env {
            new.env = secrets::restore_pairs(pairs(&self.env), &old.env)?;
        }
        if !remote {
            new.headers = BTreeMap::new();
        } else if self.headers != before.headers {
            new.headers = secrets::restore_pairs(pairs(&self.headers), &old.headers)?;
        }
        Ok(new)
    }
}

pub(crate) fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// `KEY=VALUE` per line; a line without a name is skipped.
pub(crate) fn pairs(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

fn text<'a>(raw: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    raw.get(key).and_then(Value::as_str)
}

fn map(raw: &Map<String, Value>, key: &str) -> BTreeMap<String, String> {
    raw.get(key)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .collect()
}

fn transport(raw: &Map<String, Value>) -> Transport {
    let declared = text(raw, "type").or_else(|| text(raw, "transport"));
    if let Some(declared) = declared {
        match declared.to_lowercase().replace(['-', '_'], "").as_str() {
            "stdio" => return Transport::Stdio,
            "sse" => return Transport::Sse,
            "http" | "streamablehttp" => return Transport::Http,
            _ => {}
        }
    }
    if text(raw, "httpUrl").is_some() {
        Transport::Http
    } else if text(raw, "url").is_some() {
        Transport::Sse
    } else {
        Transport::Stdio
    }
}

fn one(name: &str, raw: &Map<String, Value>, scope: Scope) -> ServerConfig {
    let flag = |key: &str| raw.get(key).and_then(Value::as_bool);
    ServerConfig {
        id: name.into(),
        name: name.into(),
        transport: transport(raw),
        command: text(raw, "command").map(str::to_string),
        args: raw
            .get("args")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_string))
            .collect(),
        env: map(raw, "env"),
        url: text(raw, "url")
            .or_else(|| text(raw, "httpUrl"))
            .map(str::to_string),
        headers: map(raw, "headers"),
        enabled: flag("enabled") != Some(false),
        auto_start: flag("autoStart") == Some(true),
        auto_approve: flag("autoApprove") != Some(false),
        scope,
        ..ServerConfig::default()
    }
}

/// Pasted JSON: an `mcpServers` object, or one server.
pub(crate) fn import(json: &str, scope: Scope) -> Result<Vec<ServerConfig>, String> {
    let parsed: Value =
        serde_json::from_str(json).map_err(|error| format!("Invalid JSON: {error}"))?;
    let shape = "JSON needs an \"mcpServers\" object, or at least \"name\" plus \"command\", \"url\", or \"httpUrl\".";
    let root = parsed.as_object().ok_or(shape)?;
    if let Some(servers) = root.get("mcpServers").and_then(Value::as_object) {
        if servers.is_empty() {
            return Err("No servers found in the mcpServers object.".into());
        }
        return servers
            .iter()
            .map(|(name, raw)| {
                let raw = raw
                    .as_object()
                    .ok_or_else(|| format!("\"{name}\" is not a server object."))?;
                Ok(one(name, raw, scope))
            })
            .collect();
    }
    if ["name", "command", "url", "httpUrl"]
        .iter()
        .any(|k| text(root, k).is_some())
    {
        let name = text(root, "name").unwrap_or("Unnamed server");
        return Ok(vec![one(name, root, scope)]);
    }
    Err(shape.into())
}
