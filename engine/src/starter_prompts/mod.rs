//! Starter rows written for a project by one of the user's configured models.
//!
//! The four rows under the message box on the home screen used to be fixed
//! templates (`workspace-starter-prompts.ts`). With this switched on in
//! Preferences, Aurora reads the project ([`brief`]), asks the chosen model
//! for the four jobs the person most likely intends next, and keeps them per
//! project ([`store`]) so they show at once the next time. Every run is logged
//! whole ([`log`]) so the quality can be judged from evidence later, the same
//! way quick replies are.
//!
//! **Why a tool.** Same reason as `reply_suggest`: the answer is data. In the
//! dry runs (2026-11-14) Composer wrapped a plain JSON answer in a code fence
//! twice, so a text answer is still read, fences and all, but the tool is
//! asked for first.
//!
//! **Thinking.** Not requested: four rows from a short brief do not need it.
//!
//! Measured before building (2026-11-14, Composer 2.5 Fast): 3,300–9,900
//! tokens in, about 700–1,100 out, 4–8 s.

pub mod brief;
pub mod commands;
#[cfg(test)]
mod live_tests;
pub mod log;
pub mod store;

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent_runtime::api_client::{ApiRequest, ReasoningRequest, ToolSchema};
use crate::agent_runtime::events::AssistantEvent;
use crate::agent_runtime::types::{ContentBlock, ConversationMessage};
use crate::api::client::ProviderConfigSnapshot;

/// Bumped whenever [`SYSTEM`] or the tool changes, so the log shows which
/// instruction produced each run.
pub const PROMPT_VERSION: &str = "starters-v2";

pub const TOOL_NAME: &str = "set_starters";

/// Four rows, each with a full message; the dry runs used 700–1,100.
const MAX_OUTPUT_TOKENS: u32 = 3_000;

const TIMEOUT: Duration = Duration::from_secs(45);

/// Rows shown under the message box.
pub const ROW_COUNT: usize = 4;

/// The longest title kept; the model is asked for 70.
const TITLE_MAX_CHARS: usize = 80;

/// What a row is for. The window maps each to its own icon; anything else the
/// model sends becomes `explain`.
const KINDS: &[&str] = &["continue", "review", "plan", "fix", "explain", "tests"];

const SYSTEM: &str = "You write the four starter rows Aurora shows under the message box when a developer opens a project in Aurora, their AI coding agent. Clicking a row puts its message in the box (or, for a row that continues a chat, opens that chat).

You are given a brief of the project: its name, stack and folder tree, and when it has any, its recent chats (the developer's own messages in order, open checklists, files the agent changed, how the agent's last reply ended), uncommitted file names, project notes and failed runs.

Write the 4 jobs this developer most likely intends to do next in THIS project.
- Their own messages are the strongest signal of what they want. Then: unfinished checklists, open questions or proposed next steps at the end of the agent's last reply, uncommitted changes, open items in the notes, failed runs.
- Ground every row in a concrete fact from the brief. Name the real files, screens or features it mentions. Never invent anything.
- A project with no chats yet: suggest good first jobs from its tree (understand how it is organized, find the entry points, what to read first, likely gaps).
- The four rows are different jobs.
- title: one line, at most 70 characters, plain words, starts with a verb. No quotes, no file paths unless short.
- prompt: the full message that goes into the box, written the way the developer would ask, specific enough to start work at once.
- kind: continue, review, plan, fix, explain or tests.
- chat_id: only for a row that carries on an existing chat whose checklist still has open steps; copy that chat's id from the brief. Clicking such a row opens that chat, so its title starts with \"Continue\". Leave chat_id out for every other row.
- why: the fact from the brief the row is based on. Not shown; used to check the rows.

Answer by calling the set_starters tool exactly once. Do not write anything else.";

fn tool_schema() -> ToolSchema {
    ToolSchema {
        name: TOOL_NAME.to_string(),
        description: "Deliver the 4 starter rows for this project.".to_string(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "rows": {
                    "type": "array",
                    "description": "Exactly 4 rows, most likely first.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": KINDS },
                            "title": { "type": "string", "description": "One line, at most 70 characters." },
                            "prompt": { "type": "string", "description": "The full message for the message box." },
                            "chat_id": { "type": "string", "description": "Only for a row that continues a chat with open checklist steps." },
                            "why": { "type": "string", "description": "The fact from the brief this row is based on." }
                        },
                        "required": ["kind", "title", "prompt", "why"]
                    }
                }
            },
            "required": ["rows"]
        }),
    }
}

/// One row under the message box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarterRow {
    pub kind: String,
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub why: String,
    /// The chat this row continues, when it has open checklist steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
}

/// What a run produced, for the caller and the log.
pub struct Run {
    pub rows: Vec<StarterRow>,
    pub record: log::RunRecord,
}

/// Ask `model` for the project's starter rows. Never fails: a failed run
/// returns no rows and a record with its `error`, so every attempt is logged
/// the same way.
pub async fn run(
    config: &ProviderConfigSnapshot,
    model: &str,
    run_id: &str,
    facts: &brief::ProjectFacts,
) -> Run {
    let started = Instant::now();
    let input = format!(
        "{}\n\nWrite this project's 4 starter rows with the {TOOL_NAME} tool.",
        brief::render(facts)
    );
    let mut record = log::RunRecord::new(run_id, model, facts, &input);

    let client = crate::api::build_api_client(config);
    let messages = vec![ConversationMessage::user_text(&input, 0)];
    let tools = [tool_schema()];
    let request = ApiRequest {
        model,
        system_prompt: Some(SYSTEM),
        messages: &messages,
        tools: &tools,
        tool_choice: Default::default(),
        temperature: Some(0.5),
        max_output_tokens: MAX_OUTPUT_TOKENS,
        reasoning: ReasoningRequest::disabled(),
        tool_bridge: None,
        session_key: None,
    };

    // Drain events concurrently: adapters `.send().await` into the channel, so
    // a full buffer would stall the stream against itself.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<AssistantEvent>(64);
    let collector = tokio::spawn(async move {
        let mut text = String::new();
        let mut thinking = String::new();
        while let Some(event) = rx.recv().await {
            match event {
                AssistantEvent::TextDelta { delta } => text.push_str(&delta),
                AssistantEvent::Thinking { text: t, .. } => thinking.push_str(&t),
                _ => {}
            }
        }
        (text, thinking)
    });
    let outcome = tokio::time::timeout(
        TIMEOUT,
        client.stream(request, tx, tokio_util::sync::CancellationToken::new()),
    )
    .await;
    let (streamed_text, streamed_thinking) = collector.await.unwrap_or_default();
    record.latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    let usage = match outcome {
        Err(_) => {
            record.error = Some(format!("no answer within {}s", TIMEOUT.as_secs()));
            record.raw_text = streamed_text;
            record.thinking = streamed_thinking;
            return Run { rows: Vec::new(), record };
        }
        Ok(Err(err)) => {
            record.error = Some(err.to_string());
            record.raw_text = streamed_text;
            record.thinking = streamed_thinking;
            return Run { rows: Vec::new(), record };
        }
        Ok(Ok(usage)) => usage,
    };

    let mut text = String::new();
    let mut thinking = String::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    let mut tool_input: Option<Value> = None;
    for block in &usage.assistant_message.blocks {
        match block {
            ContentBlock::Text { text: t } => text.push_str(t),
            ContentBlock::Thinking { text: t, .. } => thinking.push_str(t),
            ContentBlock::ToolUse { name, input, .. } => {
                tool_calls.push(json!({ "name": name, "input": input }));
                if name == TOOL_NAME && tool_input.is_none() {
                    tool_input = Some(input.clone());
                }
            }
            _ => {}
        }
    }
    record.raw_text = if text.trim().is_empty() { streamed_text } else { text };
    record.thinking = if thinking.trim().is_empty() { streamed_thinking } else { thinking };
    record.tool_calls = tool_calls;
    record.stop_reason = Some(usage.stop_reason.clone());
    record.usage = serde_json::to_value(&usage.usage).ok();

    let chat_ids: Vec<&str> = facts
        .chats
        .iter()
        .filter(|c| !c.open_steps.is_empty())
        .map(|c| c.id.as_str())
        .collect();
    let (rows, via) = read_answer(tool_input.as_ref(), &record.raw_text, &chat_ids);
    record.answered_via = via;
    record.rows = rows.clone();
    if rows.is_empty() && record.error.is_none() {
        record.error = Some("the answer held no usable row".to_string());
    }
    Run { rows, record }
}

/// The rows in a model's answer: from the tool call when there is one,
/// otherwise from JSON in its text (fenced or not). `open_chats` are the
/// chats a row may continue; any other `chat_id` is dropped.
pub fn read_answer(tool_input: Option<&Value>, text: &str, open_chats: &[&str]) -> (Vec<StarterRow>, &'static str) {
    if let Some(input) = tool_input {
        let rows = rows_from(input, open_chats);
        if !rows.is_empty() {
            return (rows, "tool");
        }
    }
    if let Some(value) = json_in_text(text) {
        let rows = rows_from(&value, open_chats);
        if !rows.is_empty() {
            return (rows, "text");
        }
    }
    (Vec::new(), "none")
}

/// The first JSON object in a text answer, inside a code fence or not.
fn json_in_text(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end > start).then(|| serde_json::from_str(&text[start..=end]).ok()).flatten()
}

/// Every row-shaped object in the answer, in order, cleaned and capped at
/// [`ROW_COUNT`]. Walks the whole value: models put the list under other keys
/// than asked (see `reply_suggest::collect_reply_texts`).
fn rows_from(value: &Value, open_chats: &[&str]) -> Vec<StarterRow> {
    let mut found = Vec::new();
    collect_rows(value, &mut found);
    found
        .into_iter()
        .filter_map(|row| clean_row(row, open_chats))
        .take(ROW_COUNT)
        .collect()
}

fn collect_rows<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if map.contains_key("title") && map.contains_key("prompt") {
                out.push(value);
                return;
            }
            for nested in map.values() {
                collect_rows(nested, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_rows(item, out)),
        _ => {}
    }
}

fn clean_row(value: &Value, open_chats: &[&str]) -> Option<StarterRow> {
    let field = |key: &str| value.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let prompt = field("prompt").to_string();
    if field("title").is_empty() || prompt.is_empty() {
        return None;
    }
    let chat_id = value
        .get("chat_id")
        .or_else(|| value.get("chatId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| open_chats.contains(id))
        .map(str::to_string);
    // A row that opens a chat says so: "Wake offline phones after engine
    // start" read as a new job and jumped into an old chat (2026-11-14).
    let raw_title = if chat_id.is_some() && !field("title").to_ascii_lowercase().starts_with("continue") {
        format!("Continue: {}", field("title"))
    } else {
        field("title").to_string()
    };
    let title = one_line(&raw_title, TITLE_MAX_CHARS);
    let kind = if chat_id.is_some() {
        "continue".to_string()
    } else {
        let kind = field("kind").to_ascii_lowercase();
        if KINDS.contains(&kind.as_str()) { kind } else { "explain".to_string() }
    };
    Some(StarterRow { kind, title, prompt, why: field("why").to_string(), chat_id })
}

/// Fold to one line and cut at a word, so a title never wraps the row list
/// into a jump when it arrives.
fn one_line(text: &str, limit: usize) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let folded = folded.trim_matches(|c| c == '"' || c == '“' || c == '”').to_string();
    if folded.chars().count() <= limit {
        return folded;
    }
    let cut: String = folded.chars().take(limit).collect();
    let at_word = cut.rfind(' ').map(|i| &cut[..i]).unwrap_or(&cut);
    format!("{}…", at_word.trim_end_matches([',', ';', ':', '-', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str) -> Value {
        json!({ "kind": "review", "title": title, "prompt": "do it", "why": "because" })
    }

    #[test]
    fn a_tool_answer_is_read_and_capped_at_four() {
        let input = json!({ "rows": [row("a"), row("b"), row("c"), row("d"), row("e")] });
        let (rows, via) = read_answer(Some(&input), "", &[]);
        assert_eq!(via, "tool");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].title, "a");
    }

    /// Composer answered like this twice in the dry runs (2026-11-14).
    #[test]
    fn a_fenced_json_text_answer_is_still_read() {
        let text = "```json\n{\"rows\":[{\"kind\":\"plan\",\"title\":\"Plan the next screen\",\"prompt\":\"Plan it\",\"why\":\"notes\"}]}\n```";
        let (rows, via) = read_answer(None, text, &[]);
        assert_eq!(via, "text");
        assert_eq!(rows[0].title, "Plan the next screen");
    }

    #[test]
    fn rows_under_another_key_are_still_found() {
        let input = json!({ "starters": { "items": [row("Review my changes")] } });
        let (rows, _) = read_answer(Some(&input), "", &[]);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn a_long_or_multiline_title_becomes_one_line_cut_at_a_word() {
        let long = "Review the twenty four uncommitted files across layout, features and the brand new component layers before committing";
        let input = json!({ "rows": [row(long), row("Plan\nthe next   screen")] });
        let (rows, _) = read_answer(Some(&input), "", &[]);
        assert!(rows[0].title.chars().count() <= TITLE_MAX_CHARS + 1, "{}", rows[0].title);
        assert!(rows[0].title.ends_with('…'));
        assert_eq!(rows[1].title, "Plan the next screen");
    }

    #[test]
    fn a_chat_id_is_kept_only_for_a_chat_with_open_steps() {
        let input = json!({ "rows": [
            { "kind": "continue", "title": "Continue it", "prompt": "go on", "why": "open", "chat_id": "open-chat" },
            { "kind": "continue", "title": "Continue done", "prompt": "go on", "why": "done", "chat_id": "finished-chat" }
        ]});
        let (rows, _) = read_answer(Some(&input), "", &["open-chat"]);
        assert_eq!(rows[0].chat_id.as_deref(), Some("open-chat"));
        assert_eq!(rows[1].chat_id, None);
    }

    /// The row from Alvan's recording (2026-11-14): it opened a chat without
    /// saying so.
    #[test]
    fn a_row_that_opens_a_chat_says_continue() {
        let input = json!({ "rows": [
            { "kind": "plan", "title": "Wake offline phones after engine start", "prompt": "go on", "why": "open", "chat_id": "c1" },
            { "kind": "continue", "title": "Continue the drawer test", "prompt": "go on", "why": "open", "chat_id": "c1" }
        ]});
        let (rows, _) = read_answer(Some(&input), "", &["c1"]);
        assert_eq!(rows[0].title, "Continue: Wake offline phones after engine start");
        assert_eq!(rows[0].kind, "continue");
        assert_eq!(rows[1].title, "Continue the drawer test", "already says it");
    }

    #[test]
    fn an_unknown_kind_becomes_explain_and_an_empty_row_is_dropped() {
        let input = json!({ "rows": [
            { "kind": "celebrate", "title": "Look around", "prompt": "Explain it", "why": "" },
            { "kind": "plan", "title": "", "prompt": "nothing", "why": "" }
        ]});
        let (rows, _) = read_answer(Some(&input), "", &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "explain");
    }

    #[test]
    fn nothing_usable_says_so() {
        let (rows, via) = read_answer(None, "Sure! Here are some ideas.", &[]);
        assert!(rows.is_empty());
        assert_eq!(via, "none");
    }

    #[test]
    fn the_tool_requires_title_prompt_kind_and_why() {
        let schema = tool_schema();
        assert_eq!(schema.name, TOOL_NAME);
        assert_eq!(
            schema.input_schema["properties"]["rows"]["items"]["required"],
            json!(["kind", "title", "prompt", "why"])
        );
    }
}
