//! A server as the engine reports it, and what the page says about it
//! (today's `useMcpStore` types, `inspect.ts` and `mcp-status.ts`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Transport {
    #[default]
    Stdio,
    Http,
    Sse,
}

impl Transport {
    pub const ALL: [Transport; 3] = [Transport::Stdio, Transport::Http, Transport::Sse];

    pub fn key(self) -> &'static str {
        match self {
            Transport::Stdio => "stdio",
            Transport::Http => "http",
            Transport::Sse => "sse",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Transport::Stdio => "Stdio",
            Transport::Http => "HTTP",
            Transport::Sse => "SSE",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Transport::Stdio => "Local process",
            Transport::Http => "Streamable HTTP",
            Transport::Sse => "HTTP+SSE",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scope {
    #[default]
    Global,
    Project,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ServerConfig {
    pub id: String,
    pub name: String,
    pub transport: Transport,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    pub auto_start: bool,
    pub auto_approve: bool,
    pub scope: Scope,
    pub source: Option<String>,
    pub tool_timeout_secs: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Error,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Connected => "Connected",
            Status::Connecting => "Connecting",
            Status::Error => "Error",
            Status::Disconnected => "Disconnected",
        }
    }
}

/// A tool or a resource: a name and what it says about itself.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct Offered {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct Server {
    pub config: ServerConfig,
    pub status: Status,
    pub tools: Vec<Offered>,
    pub resources: Vec<Offered>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct CommandCheck {
    pub found: bool,
    pub problem: Option<String>,
    pub resolved: Option<String>,
}

impl Server {
    pub fn connected(&self) -> bool {
        self.status == Status::Connected
    }

    /// "Disabled", "Off" (a project server never turned on) or the status.
    pub fn state_word(&self) -> &'static str {
        match (self.config.enabled, self.config.scope) {
            (true, _) => self.status.label(),
            (false, Scope::Project) => "Off",
            (false, Scope::Global) => "Disabled",
        }
    }

    /// The command line or the address, unmasked: see `secrets` before showing.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        let config = &self.config;
        let mut words = vec![config.name.as_str()];
        words.extend(config.command.as_deref());
        words.extend(config.args.iter().map(String::as_str));
        words.extend(config.url.as_deref());
        words.extend(self.tools.iter().map(|tool| tool.name.as_str()));
        words.join(" ").to_lowercase().contains(&query)
    }

    pub fn tool_count(&self) -> String {
        match self.tools.len() {
            1 => "1 tool".into(),
            n => format!("{n} tools"),
        }
    }
}

/// Another server's name inside a sentence: long ones are cut, the whole name
/// is on that server's own card.
fn short(name: &str) -> String {
    const MOST: usize = 40;
    match name.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_string(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IssueKind {
    Duplicate,
    Unnamed,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Issue {
    pub kind: IssueKind,
    pub message: String,
}

fn word(text: &str) -> String {
    text.trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

/// What starting this server runs, in a form two servers can be compared by.
fn launch_key(config: &ServerConfig) -> Option<String> {
    if config.transport == Transport::Stdio {
        let command = word(config.command.as_deref().unwrap_or_default());
        if command.is_empty() {
            return None;
        }
        let mut words = vec![command];
        words.extend(config.args.iter().map(|a| word(a)).filter(|a| !a.is_empty()));
        return Some(format!("stdio {}", words.join(" ")));
    }
    let url = word(config.url.as_deref().unwrap_or_default());
    (!url.is_empty()).then(|| format!("{} {url}", config.transport.key()))
}

/// `mcp-1700000000000-abc123def`: a name nobody chose.
fn generated_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('-').collect();
    matches!(parts[..], ["mcp", stamp, tail]
        if stamp.len() == 13 && stamp.bytes().all(|b| b.is_ascii_digit())
        && tail.len() == 9 && tail.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    if line.chars().count() > 80 {
        format!("{}…", line.chars().take(77).collect::<String>())
    } else {
        line.into()
    }
}

/// The first thing wrong with each server, by id.
pub(crate) fn issues(servers: &[Server]) -> HashMap<String, Issue> {
    let mut by_launch: HashMap<String, Vec<&Server>> = HashMap::new();
    for server in servers {
        if let Some(key) = launch_key(&server.config) {
            by_launch.entry(key).or_default().push(server);
        }
    }
    let mut found = HashMap::new();
    for server in servers {
        let config = &server.config;
        let twin = launch_key(config)
            .and_then(|key| by_launch.get(&key))
            .and_then(|group| group.iter().find(|s| s.config.id != config.id));
        let failure = server.error.as_deref().map(str::trim).unwrap_or_default();
        let issue = if let Some(twin) = twin {
            Some((
                IssueKind::Duplicate,
                format!("Same command as {}", short(&twin.config.name)),
            ))
        } else if generated_name(&config.name) || config.name.trim().is_empty() {
            Some((IssueKind::Unnamed, "Needs a name".into()))
        } else if server.status == Status::Error
            // A retry keeps the last error until it succeeds.
            || (server.status == Status::Connecting && !failure.is_empty())
        {
            let message = if failure.is_empty() {
                "Could not start".into()
            } else {
                first_line(failure)
            };
            Some((IssueKind::Error, message))
        } else {
            None
        };
        if let Some((kind, message)) = issue {
            found.insert(config.id.clone(), Issue { kind, message });
        }
    }
    found
}

const OUTPUT_MARKER: &str = "\n\nThe server's last output:\n";

/// The reason, and the server's last output when the engine attached it.
pub(crate) fn split_error(error: &str) -> Option<(String, Option<String>)> {
    let text = error.trim();
    if text.is_empty() {
        return None;
    }
    Some(match text.split_once(OUTPUT_MARKER) {
        Some((message, output)) => (message.trim().into(), Some(output.trim().into())),
        None => (text.into(), None),
    })
}
