//! What `/` offers: actions, skills, project rules, connected MCP servers and
//! `/image` (today's `adapters/prompt-commands.ts`). The actions show only
//! once the window says it runs them.

use serde_json::Value;

/// Declared in the order today's catalog sorts them, which is what a bare `/`
/// cuts at [`LIMIT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Action,
    Image,
    Rule,
    Mcp,
    Skill,
}

/// The order of a bare `/`'s groups.
const GROUPS: [(Kind, &str); 5] = [
    (Kind::Action, "Actions"),
    (Kind::Skill, "Skills"),
    (Kind::Rule, "Rules"),
    (Kind::Mcp, "MCP servers"),
    (Kind::Image, "Images"),
];

/// Something the window does when its row is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Summarise the earlier messages (`/compact`).
    Compact,
    /// Write quick replies to the last answer (`/suggest`).
    Suggest,
}

/// The action rows, in today's words.
pub fn actions() -> [Command; 2] {
    [
        command(
            Kind::Action,
            "compact",
            "Compact context",
            "/compact".to_string(),
            "Action",
            "compact reduce compress summarize conversation history",
        ),
        command(
            Kind::Action,
            "suggest",
            "Suggest replies",
            "/suggest".to_string(),
            "Action",
            "s suggest suggestions p prompt prompts reply replies quick answer next message",
        ),
    ]
}

pub fn ask_of(command: &Command) -> Option<Ask> {
    match (command.kind, command.id.as_str()) {
        (Kind::Action, "compact") => Some(Ask::Compact),
        (Kind::Action, "suggest") => Some(Ask::Suggest),
        _ => None,
    }
}

pub const LIMIT: usize = 80;

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub kind: Kind,
    /// Skill storage key, rule file name or server id.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub source: &'static str,
    /// Lower case, for matching.
    haystack: String,
    /// A skill of this project, which Aurora Chat does not offer.
    project_skill: bool,
}

/// The pill's id for a command, and back.
pub fn token_id(command: &Command) -> String {
    let kind = match command.kind {
        // Run at once, never left in the box.
        Kind::Action => "action",
        Kind::Image => "image",
        Kind::Rule => "rule",
        Kind::Mcp => "mcp",
        Kind::Skill => "skill",
    };
    format!("cmd:{kind}:{}", command.id)
}

pub fn parse_token_id(id: &str) -> Option<(Kind, &str)> {
    let (kind, id) = id.strip_prefix("cmd:")?.split_once(':')?;
    let kind = match kind {
        "image" => Kind::Image,
        "rule" => Kind::Rule,
        "mcp" => Kind::Mcp,
        "skill" => Kind::Skill,
        _ => return None,
    };
    Some((kind, id))
}

fn command(kind: Kind, id: &str, title: &str, subtitle: String, source: &'static str, more: &str) -> Command {
    Command {
        kind,
        id: id.to_string(),
        title: title.to_string(),
        haystack: format!("{title} {subtitle} {more}").to_lowercase(),
        subtitle,
        source,
        project_skill: false,
    }
}

pub fn image() -> Command {
    command(
        Kind::Image,
        "generate",
        "Image",
        "/image".to_string(),
        "Aurora Chat",
        "picture photo illustration generate draw render art img",
    )
}

/// The link's `native_prompt_catalog`: `{skills: [{storageKey, id, name,
/// description, triggers, source}], rules: [file name]}`.
pub fn from_catalog(catalog: &Value) -> Vec<Command> {
    let list = |name: &str| catalog[name].as_array().map(Vec::as_slice).unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let mut commands: Vec<Command> = list("rules")
        .iter()
        .filter_map(Value::as_str)
        .map(|file| {
            let title = file.strip_suffix(".md").unwrap_or(file);
            command(Kind::Rule, file, title, file.to_string(), "Project Rule", "")
        })
        .collect();
    commands.extend(list("skills").iter().map(|skill| {
        let source = text(&skill["source"]);
        let label = match source.as_str() {
            "workspace" => "Project Skill",
            "global" => "Global Skill",
            _ => "Built-in Skill",
        };
        let triggers: Vec<String> = skill["triggers"].as_array().into_iter().flatten().map(text).collect();
        let more = format!("{} {}", text(&skill["description"]), triggers.join(" "));
        let mut entry = command(
            Kind::Skill,
            &text(&skill["storageKey"]),
            &text(&skill["name"]),
            text(&skill["id"]),
            label,
            &more,
        );
        entry.project_skill = source == "workspace";
        entry
    }));
    commands
}

/// `mcp_get_servers`: only the connected ones.
pub fn from_servers(servers: &Value) -> Vec<Command> {
    connected(servers)
        .map(|server| {
            let id = server["config"]["id"].as_str().unwrap_or_default();
            let name = server["config"]["name"].as_str().unwrap_or(id);
            let count = server["tools"].as_array().map_or(0, Vec::len);
            let subtitle = if count == 1 { "1 tool".to_string() } else { format!("{count} tools") };
            command(Kind::Mcp, id, name, subtitle, "MCP Server", &format!("mcp {id}"))
        })
        .collect()
}

fn connected(servers: &Value) -> impl Iterator<Item = &Value> {
    servers.as_array().into_iter().flatten().filter(|s| s["status"] == "connected")
}

/// A chipped server as the message context wants it: its name, what its
/// tools' names start with, and those names (`mcpChipServers`).
pub fn server_chip(servers: &Value, id: &str, name: &str) -> Value {
    let prefix: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let prefix = format!("mcp_{prefix}_");
    let tools: Vec<String> = connected(servers)
        .filter(|s| s["config"]["id"] == id)
        .flat_map(|s| s["tools"].as_array().into_iter().flatten())
        .filter_map(|tool| tool["name"].as_str())
        .map(|tool| format!("{prefix}{tool}"))
        .collect();
    serde_json::json!({ "name": name, "prefix": prefix, "tools": tools })
}

/// The commands this chat may use, in catalog order. Aurora Chat has no
/// project: no rules, no project skills. `/image` needs a picture model.
pub fn available(mut commands: Vec<Command>, chat_surface: bool, pictures: bool) -> Vec<Command> {
    if chat_surface && pictures {
        commands.push(image());
    }
    if chat_surface {
        commands.retain(|c| c.kind != Kind::Rule && !c.project_skill);
    }
    commands.sort_by(|a, b| {
        a.kind.cmp(&b.kind).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    commands
}

/// The list for `query`: a bare `/` grouped by kind, a query one ranked list
/// (name starts with it, name holds it, anything else holds it).
pub fn groups(commands: &[Command], query: &str) -> Vec<(&'static str, Vec<Command>)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let head = &commands[..commands.len().min(LIMIT)];
        return GROUPS
            .iter()
            .filter_map(|(kind, label)| {
                let rows: Vec<Command> = head.iter().filter(|c| c.kind == *kind).cloned().collect();
                (!rows.is_empty()).then_some((*label, rows))
            })
            .collect();
    }
    let mut scored: Vec<(u8, &Command)> = commands
        .iter()
        .filter_map(|c| {
            let title = c.title.to_lowercase();
            let score = if title.starts_with(&q) {
                0
            } else if title.contains(&q) {
                1
            } else if c.haystack.contains(&q) {
                2
            } else {
                return None;
            };
            Some((score, c))
        })
        .collect();
    // Stable: ties keep the catalog's order.
    scored.sort_by_key(|(score, _)| *score);
    let rows: Vec<Command> = scored.into_iter().take(LIMIT).map(|(_, c)| c.clone()).collect();
    if rows.is_empty() {
        Vec::new()
    } else {
        vec![("Matches", rows)]
    }
}

/// The `/query` that ends at `caret`, if the `/` starts the text or follows a
/// space (so a path's `/` never opens the list). Returns where the `/` is.
pub fn trigger(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('/')?;
    let query = &before[at + 1..];
    let starts_word = before[..at]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || c == '\u{200B}');
    let word = query.len() <= 48 && query.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    (starts_word && word).then_some((at, query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> Vec<Command> {
        from_catalog(&json!({
            "rules": ["style.md"],
            "skills": [
                {"storageKey": "global:a", "id": "a", "name": "Review", "description": "Check the style",
                 "triggers": [], "source": "global"},
                {"storageKey": "workspace:b", "id": "b", "name": "style-guide", "description": "",
                 "triggers": ["css"], "source": "workspace"},
            ],
        }))
    }

    fn titles(groups: &[(&str, Vec<Command>)]) -> Vec<String> {
        groups.iter().flat_map(|(_, rows)| rows.iter().map(|r| r.title.clone())).collect()
    }

    #[test]
    fn a_bare_slash_groups_by_kind_and_a_query_ranks_one_list() {
        let commands = available(catalog(), false, false);
        let bare = groups(&commands, "");
        assert_eq!(bare.iter().map(|g| g.0).collect::<Vec<_>>(), ["Skills", "Rules"]);
        // Name starts with it (rule before skill, catalog order), then a
        // description that holds it.
        assert_eq!(titles(&groups(&commands, "sty")), ["style", "style-guide", "Review"]);
        assert_eq!(titles(&groups(&commands, "css")), ["style-guide"]);
        assert!(groups(&commands, "zzz").is_empty());
    }

    #[test]
    fn chat_has_no_rules_or_project_skills_and_image_only_with_a_picture_model() {
        assert_eq!(titles(&groups(&available(catalog(), true, true), "")), ["Review", "Image"]);
        assert_eq!(titles(&groups(&available(catalog(), true, false), "")), ["Review"]);
    }

    #[test]
    fn a_slash_inside_a_path_does_not_open_the_list() {
        assert_eq!(trigger("/re", 3), Some((0, "re")));
        assert_eq!(trigger("use /re", 7), Some((4, "re")));
        assert_eq!(trigger("src/re", 6), None);
        assert_eq!(trigger("/a b", 4), None);
    }

    #[test]
    fn a_chipped_server_names_its_tools() {
        let servers = json!([{"config": {"id": "har-analyzer", "name": "HAR"}, "status": "connected",
                             "tools": [{"name": "load"}]}]);
        assert_eq!(
            server_chip(&servers, "har-analyzer", "HAR"),
            json!({"name": "HAR", "prefix": "mcp_har_analyzer_", "tools": ["mcp_har_analyzer_load"]})
        );
    }
}
