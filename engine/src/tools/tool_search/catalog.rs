//! Searchable metadata and already-guarded executors, owned by one turn.
use super::validation::ValidatedExecutor;
use crate::agent_runtime::tool_executor::{ToolError, ToolExecutor};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Optional tools that became available after the turn began: today the
/// tools of an MCP server that finished starting mid-turn. Asked before every
/// search and call; returns executors built and guarded exactly as the
/// turn-start ones were.
pub type LateTools = Arc<dyn Fn() -> Vec<Arc<dyn ToolExecutor>> + Send + Sync>;

pub(super) struct ToolCatalog {
    tools: RwLock<BTreeMap<String, Arc<ValidatedExecutor>>>,
    late: Option<LateTools>,
}

impl ToolCatalog {
    pub fn new(tools: Vec<Arc<dyn ToolExecutor>>) -> Self {
        Self::with_late(tools, None)
    }

    pub fn with_late(tools: Vec<Arc<dyn ToolExecutor>>, late: Option<LateTools>) -> Self {
        Self {
            tools: RwLock::new(
                tools
                    .into_iter()
                    .filter(|tool| !super::TOOL_NAMES.contains(&tool.name()))
                    .map(|tool| {
                        (
                            tool.name().to_owned(),
                            Arc::new(ValidatedExecutor::new(tool)),
                        )
                    })
                    .collect(),
            ),
            late,
        }
    }

    /// Add what became available since the turn began. Only adds: a tool the
    /// catalog already holds keeps its executor, so a search result the model
    /// has already read stays true for the rest of the turn.
    ///
    /// Why it exists (2026-11-03, thread `cff14be3`): qg-probe finished
    /// starting 28 s into a turn, the person's next message (steered into that
    /// turn) named its tools as connected, and `select:` plus `call_tool` both
    /// answered "not found" because this catalog was fixed at turn start. The
    /// next turn found them at once.
    fn refresh(&self) {
        let Some(late) = &self.late else { return };
        let fresh = late();
        if fresh.is_empty() {
            return;
        }
        let mut tools = self.tools.write();
        let mut added = Vec::new();
        for tool in fresh {
            let name = tool.name().to_owned();
            if super::TOOL_NAMES.contains(&name.as_str()) || tools.contains_key(&name) {
                continue;
            }
            tools.insert(name.clone(), Arc::new(ValidatedExecutor::new(tool)));
            added.push(name);
        }
        if !added.is_empty() {
            crate::logging::log_info(
                "tool_search",
                &format!(
                    "{} optional tool(s) became available mid-turn: {}",
                    added.len(),
                    added.join(", ")
                ),
            );
        }
    }

    pub fn get(&self, name: &str, input: &Value) -> Result<Arc<dyn ToolExecutor>, ToolError> {
        self.refresh();
        let tool = self.tools.read().get(name).cloned().ok_or_else(|| ToolError::NotFound(missing_tool_message(name)))?;
        tool.validate(input)?;
        Ok(tool)
    }
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        schema_offset: Option<usize>,
    ) -> Result<Value, ToolError> {
        self.refresh();
        let tools_held = self.tools.read();
        // Large third-party schemas are paged as JSON text, never silently
        // shortened by the runtime's generic result clamp.
        //
        // `schema_offset: 0` on an ordinary keyword search is NOT a paging
        // request. The field declares `minimum: 0`, so zero is its own default,
        // and a model that spells the default out was refused with
        // "schema_offset requires select:one_exact_tool_name" — an error for
        // asking a perfectly valid question, which cost a turn and sent the
        // model looking for a different way to find browser tools
        // (`reports/aurora-issues.md`, 2026-09-08). Only a NON-ZERO offset is a
        // claim about a page, and only that still has to name one exact tool.
        let schema_offset =
            schema_offset.filter(|offset| *offset > 0 || query.starts_with("select:"));
        if let Some(offset) = schema_offset {
            let name = query
                .strip_prefix("select:")
                .filter(|name| !name.contains(','))
                .ok_or_else(|| {
                    ToolError::InvalidInput(
                        "schema_offset requires select:one_exact_tool_name.".into(),
                    )
                })?;
            let tool = tools_held
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name.trim()))
                .map(|(_, tool)| tool)
                .ok_or_else(|| ToolError::NotFound(name.into()))?;
            let length = definition_text(tool.definition()).chars().count();
            if offset >= length {
                return Err(ToolError::InvalidInput(format!("schema_offset {offset} is outside this schema ({length} characters). Search this exact tool again to restart paging.")));
            }
            return Ok(schema_page(tool.definition(), offset));
        }
        let exact = query.strip_prefix("select:").map(|list| {
            list.split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        });
        let terms = query
            .to_ascii_lowercase()
            .split_whitespace()
            .map(fold_separators)
            .collect::<Vec<_>>();
        let mut matches = Vec::new();
        for (name, tool) in tools_held.iter() {
            let lower_name = fold_separators(&name.to_ascii_lowercase());
            let score = if let Some(names) = &exact {
                if names.contains(&lower_name) {
                    1
                } else {
                    0
                }
            } else {
                let description = fold_separators(&tool.definition().description.to_ascii_lowercase());
                let mut score = 0;
                for term in &terms {
                    if let Some(required) = term.strip_prefix('+') {
                        if !lower_name.contains(required) {
                            score = 0;
                            break;
                        }
                        score += 4;
                    } else {
                        score += u32::from(lower_name.contains(term)) * 3;
                        score += u32::from(description.contains(term));
                    }
                }
                score
            };
            if score > 0 {
                matches.push((score, name, tool));
            }
        }
        matches.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        let total = matches.len();
        let mut bytes = 0;
        let mut tools = Vec::new();
        for (_, _, tool) in matches.into_iter().take(limit) {
            let schema = tool.definition();
            let mut result = json!({"name": schema.name, "description": schema.description, "parameters": schema.input_schema});
            if result.to_string().len() > 40 * 1024 {
                result = schema_page(schema, 0);
            }
            let size = result.to_string().len();
            if !tools.is_empty() && bytes + size > 48 * 1024 {
                break;
            }
            bytes += size;
            tools.push(result);
        }
        let returned = tools.len();
        let missing = exact
            .unwrap_or_default()
            .into_iter()
            .filter(|name| !tools_held.keys().any(|key| key.eq_ignore_ascii_case(name)))
            .collect::<Vec<_>>();
        Ok(
            json!({"tools": tools, "total_matches": total, "has_more": total > returned, "not_found": missing,
                "note": if total == 0 { "No matching optional tools are available this turn. Try a broader task keyword or connect the required MCP server." } else { "Use call_tool with a returned name and an arguments object matching its parameters. Direct tool definitions are unchanged." }
            }),
        )
    }
}

/// What `call_tool` says for a name this turn's catalog lacks.
///
/// A `browser_*` name gets the reason rather than a bare "not found": the
/// browser panel exists only in the Aurora desktop app, so a turn from the
/// terminal app or a server has none, and the system prompt still describes it
/// there (it follows the setting alone, so a conversation sends the same prompt
/// from every client and keeps its cache). Browser control switched off in
/// Settings lands here too, so the answer names both.
fn missing_tool_message(name: &str) -> String {
    if name.starts_with("browser_") {
        return format!(
            "{name}. There is no browser in this turn: the browser panel lives in the Aurora desktop \
             app, and either this message came from somewhere without it (the Aurora terminal app or \
             a server) or Browser control is off in Settings. Do the work without the browser, or tell \
             the user to continue this conversation in the Aurora app."
        );
    }
    format!(
        "{name}. It is not in this turn's optional-tool catalog. Use tool_search to find an available \
         tool. Core tools must be called directly."
    )
}

/// `-` and `.` read as `_` for keyword matching: an MCP server named
/// `har-analyzer` has tools named `mcp_har_analyzer_…`, and a model searching
/// the server's own name found nothing, three times (2026-11-01). Exact
/// `select:` names are compared as written.
fn fold_separators(text: &str) -> String {
    text.replace(['-', '.'], "_")
}

fn schema_page(schema: &crate::agent_runtime::api_client::ToolSchema, offset: usize) -> Value {
    let text = definition_text(schema);
    let total = text.chars().count();
    // At most 24 KiB after JSON escaping, including pathological Unicode.
    let page: String = text.chars().skip(offset).take(4_000).collect();
    let end = offset.saturating_add(page.chars().count());
    json!({"name":schema.name, "description":preview_description(&schema.description),
        "definition_page":{"text":page,"offset":offset,"total_chars":total,"next_offset":if end < total {Some(end)} else {None}},
        "note":"This schema is paged. Read every definition_page before invoking it; concatenate the text as JSON to recover the full description and parameters. Call tool_search with the query below and schema_offset equal to next_offset for the next page.",
        "query":format!("select:{}",schema.name)})
}

/// How much of a paged tool's description rides on the envelope, and what it
/// says when that is not all of it.
pub(super) const DESCRIPTION_PREVIEW_CHARS: usize = 1_000;

/// The description a paged result carries, and a marker when it is cut.
///
/// It used to be `take(1_000)` with nothing said, so a long description ended
/// mid-sentence and read as the whole thing. Found by the harness rig on
/// 2026-09-06: *"the top-level description field is truncated whenever
/// schema_offset is non-zero, with no ellipsis or marker."*
///
/// Silent truncation is the worst shape for this field, because the reader
/// cannot tell a complete short description from a cut long one — and a model
/// that believes it has read the whole contract stops looking. The full text is
/// in the pages either way; this only has to stop pretending otherwise.
pub(super) fn preview_description(description: &str) -> String {
    let total = description.chars().count();
    if total <= DESCRIPTION_PREVIEW_CHARS {
        return description.to_string();
    }
    let kept: String = description.chars().take(DESCRIPTION_PREVIEW_CHARS).collect();
    format!(
        "{kept}\n\n[preview cut at {DESCRIPTION_PREVIEW_CHARS} of {total} characters — the \
         complete description is inside definition_page.text; concatenate every page to read it]"
    )
}

fn definition_text(schema: &crate::agent_runtime::api_client::ToolSchema) -> String {
    json!({"name":schema.name,"description":schema.description,"parameters":schema.input_schema})
        .to_string()
}

#[cfg(test)]
mod missing_tool_tests {
    use super::missing_tool_message;

    #[test]
    fn a_missing_browser_tool_says_where_the_browser_is() {
        let message = missing_tool_message("browser_navigate");
        assert!(message.starts_with("browser_navigate. There is no browser in this turn"), "{message}");
        assert!(message.contains("Aurora desktop app") && message.contains("Browser control is off"));
    }

    #[test]
    fn any_other_missing_tool_keeps_its_old_answer() {
        assert_eq!(
            missing_tool_message("mcp_x_y"),
            "mcp_x_y. It is not in this turn's optional-tool catalog. Use tool_search to find an \
             available tool. Core tools must be called directly."
        );
    }
}
