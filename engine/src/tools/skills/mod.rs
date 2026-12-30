//! `aurora_skill_search` and `aurora_skill_load`, run by the engine.
//!
//! Until 2026-12-09 the window ran both (`services/tools/aurora-tools.ts`,
//! `runSkillSearch` / `runSkillLoad` over `services/skills/skills.ts`) through
//! the frontend bridge, so a turn with no window open waited on them. They
//! only read skill files, which the engine already finds for the system
//! prompt (`turn_build::skills`, proven equal to the window's discovery on
//! every shadowed turn).
//!
//! Not native tools in the usual sense: they are not in the base registry and
//! not counted in `BUILTIN_TOOL_COUNT`. The per-turn registry swaps one in for
//! the bridge entry of the same name ([`engine_executor`]), keeping the
//! window's name, description and schema and its place in the tool list, so
//! the request the provider caches is the same bytes as before the move.
//! Results are the window's JSON, field for field, and a failure is the
//! window bridge's `{"error", "tool"}` envelope.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::ipc::AllowedTool;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor};
use crate::agent_runtime::turn_build::skills::{
    self as catalog, collapse_whitespace_to_dash, global_skills_root, load_all_skills, locale_cmp,
    normalize, normalize_storage_key, Skill,
};

pub const SEARCH: &str = "aurora_skill_search";
pub const LOAD: &str = "aurora_skill_load";

/// The engine's executor for a window-advertised skill tool, or `None` for
/// any other name (which stays bridged).
#[must_use]
pub fn engine_executor(tool: &AllowedTool) -> Option<Arc<dyn ToolExecutor>> {
    let kind = match tool.name.as_str() {
        SEARCH => Kind::Search,
        LOAD => Kind::Load,
        _ => return None,
    };
    Some(Arc::new(SkillTool { tool: tool.clone(), kind }))
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Search,
    Load,
}

#[derive(Debug)]
struct SkillTool {
    /// The window's own definition, sent to the model unchanged.
    tool: AllowedTool,
    kind: Kind,
}

#[async_trait]
impl ToolExecutor for SkillTool {
    fn name(&self) -> &str {
        self.tool.name.as_str()
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.tool.name.clone(),
            description: self.tool.description.clone(),
            input_schema: self.tool.parameters.clone(),
        }
    }

    fn concurrency_safe(&self) -> bool {
        true
    }

    async fn execute(&self, input: Value, context: &ToolContext) -> Result<String, ToolError> {
        let workspace = context.workspace_root.as_ref().map(|root| root.to_string_lossy().into_owned());
        let kind = self.kind;
        let outcome = tokio::task::spawn_blocking(move || {
            let skills = load_all_skills(workspace.as_deref(), global_skills_root().as_deref());
            match kind {
                Kind::Search => Ok(search(&skills, &input)),
                Kind::Load => load(&skills, &input),
            }
        })
        .await
        .map_err(|error| ToolError::Execution(format!("reading the skills stopped: {error}")))?;
        outcome.map_err(|message| {
            ToolError::Execution(
                serde_json::json!({ "error": message, "tool": self.tool.name }).to_string(),
            )
        })
    }
}

/// One `aurora_skill_search` hit (`SkillSearchResult`), in the window's key order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult<'a> {
    id: &'a str,
    name: &'a str,
    description: &'a str,
    source: &'static str,
    source_path: &'a str,
    triggers: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    same_name_as: Option<Vec<&'a str>>,
}

#[derive(Serialize)]
struct SearchReply<'a> {
    count: usize,
    query: Option<&'a str>,
    results: Vec<SearchResult<'a>>,
}

/// `coerceLimit`: a finite number, or a string that reads as one, else 30.
fn coerce_limit(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().filter(|n| n.is_finite()).unwrap_or(30.0),
        Some(Value::String(s)) => {
            let s = catalog::js_trim(s);
            if s.is_empty() {
                0.0
            } else {
                s.parse::<f64>().ok().filter(|n| n.is_finite()).unwrap_or(30.0)
            }
        }
        _ => 30.0,
    }
}

/// `runSkillSearch` + `searchSkillCandidates`.
fn search(skills: &[Skill], input: &Value) -> String {
    let query = input.get("query").and_then(Value::as_str);
    // `Math.max(1, Math.min(limit, 100))`, then `slice` truncates.
    let cap = coerce_limit(input.get("limit")).min(100.0).max(1.0).trunc() as usize;
    let source = input
        .get("source")
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "builtin" | "workspace" | "global"));

    let trimmed = query.map(catalog::js_trim).unwrap_or("");
    let picked: Vec<&Skill> = if trimmed.is_empty() {
        skills.iter().take(cap).collect()
    } else {
        let needle = trimmed.to_lowercase();
        // Each word scores on its own, plus the whole phrase when there are
        // several (`searchSkillCandidates`).
        let mut words: Vec<&str> = Vec::new();
        for word in needle.split_whitespace() {
            if !words.contains(&word) {
                words.push(word);
            }
        }
        let mut scored: Vec<(u32, &Skill)> = skills
            .iter()
            .map(|skill| {
                let phrase = if words.len() > 1 { score(skill, &needle) } else { 0 };
                (words.iter().map(|word| score(skill, word)).sum::<u32>() + phrase, skill)
            })
            .filter(|(score, _)| *score > 0)
            .collect();
        scored.sort_by(|(a, left), (b, right)| b.cmp(a).then_with(|| locale_cmp(&left.name, &right.name)));
        scored.into_iter().take(cap).map(|(_, skill)| skill).collect()
    };

    let results: Vec<SearchResult<'_>> = picked
        .into_iter()
        .filter(|skill| source.is_none_or(|wanted| skill.source.as_str() == wanted))
        .map(|skill| to_result(skill, skills))
        .collect();
    serde_json::to_string(&SearchReply { count: results.len(), query, results })
        .unwrap_or_else(|error| format!("{{\"error\":\"{error}\"}}"))
}

/// `toSearchResult`: the hit, plus the other ids sharing its name.
fn to_result<'a>(skill: &'a Skill, skills: &'a [Skill]) -> SearchResult<'a> {
    let key = catalog::js_trim(&skill.name).to_lowercase();
    let others: Vec<&str> = skills
        .iter()
        .filter(|other| catalog::js_trim(&other.name).to_lowercase() == key && other.id != skill.id)
        .map(|other| other.id.as_str())
        .collect();
    SearchResult {
        id: &skill.id,
        name: &skill.name,
        description: &skill.description,
        source: skill.source.as_str(),
        source_path: &skill.source_path,
        triggers: &skill.triggers,
        same_name_as: (!others.is_empty()).then_some(others),
    }
}

/// `scoreSkillMatch`.
fn score(skill: &Skill, needle: &str) -> u32 {
    let mut score = 0;
    if skill.id.contains(needle) {
        score += 50;
    }
    if skill.name.to_lowercase().contains(needle) {
        score += 30;
    }
    if skill.description.to_lowercase().contains(needle) {
        score += 15;
    }
    if skill.triggers.iter().any(|trigger| trigger.to_lowercase().contains(needle)) {
        score += 8;
    }
    score
}

#[derive(Serialize)]
struct LoadReply<'a> {
    id: &'a str,
    name: &'a str,
    description: &'a str,
    source: &'static str,
    path: &'a str,
    triggers: &'a [String],
    content: &'a str,
}

/// `runSkillLoad` + `findSkillById`. `Err` carries the window's message.
fn load(skills: &[Skill], input: &Value) -> Result<String, String> {
    let id = input.get("id").and_then(Value::as_str).map(catalog::js_trim).unwrap_or("");
    if id.is_empty() {
        return Err("aurora_skill_load: `id` is required".to_string());
    }
    let wanted = collapse_whitespace_to_dash(&normalize(id));
    let found = skills.iter().find(|skill| skill.id == wanted).or_else(|| {
        let key = normalize_storage_key(id);
        skills.iter().find(|skill| normalize_storage_key(&skill.storage_key) == key)
    });
    let Some(skill) = found else {
        // A path is the mistake this tool actually gets: a skill's own
        // SKILL.md points at `references/…` and this is the nearest tool.
        if id.contains('/') || id.contains('\\') {
            return Err(format!(
                "aurora_skill_load takes a skill id, not a path — got '{id}'. Load the skill by its id \
                 (the folder name, e.g. 'surface-philosophy'), and read a file inside it with file_read."
            ));
        }
        return Err(format!("Skill not found: '{id}'"));
    };
    serde_json::to_string(&LoadReply {
        id: &skill.id,
        name: &skill.name,
        description: &skill.description,
        source: skill.source.as_str(),
        path: &skill.source_path,
        triggers: &skill.triggers,
        content: &skill.content,
    })
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::turn_build::skills::SkillSource;
    use serde_json::json;

    fn skill(id: &str, name: &str, description: &str, triggers: &[&str], source: SkillSource) -> Skill {
        Skill {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            triggers: triggers.iter().map(|t| t.to_string()).collect(),
            content: format!("# {name}\nbody"),
            preview_lines: Vec::new(),
            source,
            source_path: format!("E:/p/.aurora/skills/{id}/skill.md"),
            source_dir: None,
            storage_key: format!("{}:e:/p/.aurora/skills/{id}/skill.md", source.as_str()),
        }
    }

    fn catalogue() -> Vec<Skill> {
        vec![
            skill("rust-core", "Rust core", "Rust services", &["cargo"], SkillSource::Workspace),
            skill("typescript", "TypeScript", "Node test runner", &[], SkillSource::Workspace),
            skill("ts-dup", "TypeScript", "Another copy", &[], SkillSource::Global),
        ]
    }

    #[test]
    fn search_keeps_the_windows_shape_and_key_order() {
        let reply = search(&catalogue(), &json!({ "query": "cargo" }));
        assert_eq!(
            reply,
            r#"{"count":1,"query":"cargo","results":[{"id":"rust-core","name":"Rust core","description":"Rust services","source":"workspace","sourcePath":"E:/p/.aurora/skills/rust-core/skill.md","triggers":["cargo"]}]}"#
        );
    }

    #[test]
    fn every_word_scores_and_duplicates_name_each_other() {
        let reply: Value = serde_json::from_str(&search(&catalogue(), &json!({ "query": "node test typescript" }))).unwrap();
        assert_eq!(reply["count"], 2);
        assert_eq!(reply["results"][0]["id"], "typescript", "name + description beat name alone");
        assert_eq!(reply["results"][0]["sameNameAs"], json!(["ts-dup"]));
    }

    #[test]
    fn no_query_lists_in_catalogue_order_and_the_source_filter_runs_after_the_cap() {
        let reply: Value = serde_json::from_str(&search(&catalogue(), &json!({ "limit": "2", "source": "global" }))).unwrap();
        assert_eq!(reply["count"], 0, "the global skill is third; the cap of 2 came first");
        assert_eq!(reply["query"], Value::Null);
        let all: Value = serde_json::from_str(&search(&catalogue(), &json!({ "limit": 0 }))).unwrap();
        assert_eq!(all["count"], 1, "a limit under 1 still returns one");
    }

    #[test]
    fn load_finds_by_id_or_storage_key_and_says_why_it_failed() {
        let skills = catalogue();
        let loaded: Value = serde_json::from_str(&load(&skills, &json!({ "id": "  Rust-Core " })).unwrap()).unwrap();
        assert_eq!(loaded["path"], "E:/p/.aurora/skills/rust-core/skill.md");
        assert_eq!(loaded["content"], "# Rust core\nbody");
        let by_key = load(&skills, &json!({ "id": "WORKSPACE:E:\\p\\.aurora\\skills\\typescript\\skill.md" }));
        assert!(by_key.unwrap().contains("\"id\":\"typescript\""));
        assert_eq!(load(&skills, &json!({})).unwrap_err(), "aurora_skill_load: `id` is required");
        assert_eq!(load(&skills, &json!({ "id": "nope" })).unwrap_err(), "Skill not found: 'nope'");
        // Seen in thread `cfa53da5`: a skill's SKILL.md said to read
        // `references/audit.md`, the model handed the path to this tool, got a
        // bare "not found" and dropped the skill's audit step.
        assert!(load(&skills, &json!({ "id": "rust-core/references/a.md" })).unwrap_err().contains("not a path"));
        let windows = load(
            &skills,
            &json!({ "id": "C:\\Users\\Alvan\\.claude\\skills\\surface-philosophy\\references\\audit.md" }),
        )
        .unwrap_err();
        assert!(windows.contains("takes a skill id, not a path") && windows.contains("file_read"), "{windows}");
    }
}
