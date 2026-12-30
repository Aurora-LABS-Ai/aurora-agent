//! A message sent while a reply runs. The engine holds it (a second one joins
//! the first) and reads it at the next tool result. These are the link's three
//! commands for the message box: queue one, read what waits, take it back.

use aurora_lib::native::{self, AgentRegistry, CommandContext};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::pictures;

pub const ENQUEUE: &str = "native_enqueue";
pub const QUEUED: &str = "native_queued";
pub const TAKE: &str = "native_take_queued";

pub fn handles(command: &str) -> bool {
    matches!(command, ENQUEUE | QUEUED | TAKE)
}

/// The engine cuts this pair back out of the row it shows and saves.
const OPEN: &str = "<steering_context>";
const CLOSE: &str = "</steering_context>";

/// What `/` pills add to a message that goes in mid-reply, composed by the
/// engine's own builders: rules, chipped servers, `/image`, then skills. The
/// running turn's system prompt cannot change, so they ride in the message.
/// Reads rule and skill folders: call off the async threads.
fn steering(args: &Value, registry: &AgentRegistry, global_skills: Option<String>) -> Result<Option<String>, String> {
    let strings = |name: &str| -> Vec<String> {
        args[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    let (skill_keys, rule_files) = (strings("skillKeys"), strings("ruleFiles"));
    let workspace = args["workspace"].as_str().filter(|w| !w.is_empty()).map(str::to_string);
    // As for a sent message: what cannot be read stops it, by name.
    let rules = workspace.as_deref().map(|w| native::load_project_rules(std::path::Path::new(w)));
    for file in &rule_files {
        if !rules.iter().flatten().any(|rule| rule.filename == *file) {
            return Err(format!("The attached rule “{file}” cannot be read."));
        }
    }
    if !skill_keys.is_empty() {
        let known = native::load_all_skills(workspace.as_deref(), global_skills.as_deref());
        for key in &skill_keys {
            // The engine matches keys without case or slash direction.
            let plain = |k: &str| k.replace('\\', "/").to_lowercase();
            if !known.iter().any(|skill| plain(&skill.storage_key) == plain(key)) {
                return Err(format!("The attached skill “{key}” cannot be read."));
            }
        }
    }
    let facts = match args["context"].clone() {
        Value::Null => Default::default(),
        given => serde_json::from_value(given).map_err(|_| "this message's context could not be read")?,
    };
    let context = native::compose_message_context(
        &facts,
        workspace.as_deref().map(std::path::Path::new),
        &rule_files,
    );
    let mut turn = native::TurnFacts::default();
    turn.workspace_path = workspace;
    turn.explicit_skill_keys = skill_keys;
    turn.global_skills_root = global_skills;
    Ok(native::context_with_required_skills(context, &registry.app_settings(), turn))
}

/// The words of a waiting message, without what [`steering`] added. Joined
/// messages may hold several.
fn without_steering(content: &str) -> String {
    let mut rest = content.to_string();
    while let Some(start) = rest.find(OPEN) {
        let Some(end) = rest[start..].find(CLOSE).map(|at| start + at + CLOSE.len()) else { break };
        let head = rest[..start].trim_end();
        let tail = rest[end..].trim_start_matches('\n');
        rest = match (head.is_empty(), tail.is_empty()) {
            (false, false) => format!("{head}\n{tail}"),
            (false, true) => head.to_string(),
            _ => tail.to_string(),
        };
    }
    rest
}

/// `{threadId, text, pictures: [base64], skillKeys, ruleFiles, chips, context,
/// workspace}` for [`ENQUEUE`], `{threadId}` for the others. Answers what waits,
/// `{text, pictures: [base64]}`, or null.
pub async fn run(
    command: &str,
    args: Value,
    registry: &AgentRegistry,
    context: &CommandContext,
) -> Result<Value, String> {
    let thread = args["threadId"].as_str().unwrap_or_default().to_string();
    if thread.is_empty() {
        return Err("a queued message needs a chat".into());
    }
    if command == ENQUEUE {
        let words = args["text"].as_str().unwrap_or_default().to_string();
        let mut files = Vec::new();
        for picture in args["pictures"].as_array().into_iter().flatten() {
            let body = picture.as_str().unwrap_or_default();
            files.push(STANDARD.decode(body).map_err(|_| "a picture could not be read".to_string())?);
        }
        let shown = tokio::task::spawn_blocking(move || pictures::attach(&words, files))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?
            .0;
        let global = native::dispatch(context, "get_global_skills_path", Value::Null)
            .await
            .map_err(|e| e.to_string())?;
        let global = global.as_str().map(str::to_string);
        let added = tokio::task::block_in_place(|| steering(&args, registry, global))?;
        let text = match &added {
            Some(blocks) => format!("{shown}\n\n{OPEN}\n{blocks}\n{CLOSE}"),
            None => shown.clone(),
        };
        // The model gets `text`; the row in the chat shows `displayText`.
        let args = json!({ "threadId": thread, "text": text, "displayText": shown,
            "chips": args["chips"], "origin": "user" });
        native::dispatch(context, "agent_enqueue_message", args).await.map_err(|e| e.to_string())?;
    }
    let waiting = waiting(registry.waiting_person_text(&thread));
    if command == TAKE && !waiting.is_null() {
        let args = json!({ "threadId": thread });
        native::dispatch(context, "agent_cancel_queued_message", args)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(waiting)
}

/// The engine's copy of a waiting message as words and pictures.
fn waiting(content: Option<String>) -> Value {
    let Some(content) = content else { return Value::Null };
    let (words, pictures) = pictures::split(&without_steering(&content));
    let pictures: Vec<String> = pictures.iter().map(|p| STANDARD.encode(&p.data)).collect();
    json!({ "text": words, "pictures": pictures })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_added_blocks_never_show_as_words() {
        let one = format!("a\n\n{OPEN}\nrules\n{CLOSE}");
        assert_eq!(without_steering(&one), "a");
        assert_eq!(without_steering(&format!("{one}\nb\n\n{OPEN}\nx\n{CLOSE}")), "a\nb");
        assert_eq!(without_steering("plain\nwords"), "plain\nwords");
    }

    #[test]
    fn what_waits_is_words_and_pictures() {
        assert_eq!(waiting(None), Value::Null);
        let content = "a\nb\n\n<aurora_image media_type=\"image/jpeg\">AAAA</aurora_image>";
        assert_eq!(waiting(Some(content.into())), json!({ "text": "a\nb", "pictures": ["AAAA"] }));
    }
}
