//! Commands the message box and the home screen need that the desktop build
//! answers outside the engine's named commands, or does in its own window:
//! typing help (`typing_assist_*`, local, no model), quick replies after a
//! reply (`native_suggest`) and a project's starter rows
//! (`native_starters_write`). Keys and settings stay here.

use std::sync::{Arc, OnceLock};

use anyhow::anyhow;
use aurora_host::Host as _;
use aurora_lib::native::{self, TurnValues};
use serde_json::{json, Value};

use crate::EngineLink;

const SUGGEST: &str = "native_suggest";
const STARTERS: &str = "native_starters_write";
const REFINE_PREFS: &str = "aurora-agent-window-refine";

pub(crate) fn handles(command: &str) -> bool {
    command.starts_with("typing_assist_") || command == SUGGEST || command == STARTERS
}

/// One engine per process: it indexes its dictionaries once.
fn typing() -> &'static Arc<native::TypingAssistState> {
    static STATE: OnceLock<Arc<native::TypingAssistState>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

/// Save the learned words; the window is closing.
pub(crate) fn flush_typing() {
    if let Some(engine) = typing().engine() {
        engine.flush();
    }
}

fn text_of(args: &Value, key: &str) -> String {
    args[key].as_str().unwrap_or_default().to_string()
}

/// The dictionaries lie beside the program (the engine also looks where it was
/// built), and are copied into the data folder on first use.
fn load_typing() -> Result<(), String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    native::load_typing_assist(typing(), &beside)
}

/// The words of a saved chat's last exchange, person's then agent's.
fn last_exchange(chat: &Value) -> Option<(String, String)> {
    let messages = chat["messages"].as_array()?;
    let last = |role: &str| {
        messages
            .iter()
            .rev()
            .filter(|m| m["role"] == role)
            .filter_map(|m| m["content"].as_str())
            .map(native::strip_aurora_image_blocks)
            .find(|words| !words.trim().is_empty())
    };
    let reply = last("assistant")?;
    Some((last("user").unwrap_or_default().trim().to_string(), reply.trim().to_string()))
}

impl EngineLink {
    pub(crate) async fn local_help(&self, command: &str, args: Value) -> Result<Value, String> {
        match command {
            SUGGEST => self.quick_replies(&args).await,
            STARTERS => self.write_starters(&args).await,
            _ => self.typing_help(command.to_string(), args).await,
        }
    }

    /// Off the window's thread: a lookup walks the dictionary, `learn` and
    /// `flush` write a file.
    async fn typing_help(&self, command: String, args: Value) -> Result<Value, String> {
        self.on_engine(async move {
            let work = move || -> Result<Value, String> {
                if command == "typing_assist_ensure_ready" {
                    return load_typing().map(|()| Value::Bool(true));
                }
                // Not loaded: no help, and nothing wrong.
                let Some(engine) = typing().engine() else {
                    return Ok(Value::Null);
                };
                Ok(match command.as_str() {
                    "typing_assist_query" => {
                        let want = |key: &str| args[key].as_bool().unwrap_or(false);
                        engine
                            .query(&text_of(&args, "textBeforeCaret"), want("wantCompletion"), want("wantNextWord"))
                            .map_or(Value::Null, |ghost| json!({ "insert": ghost.insert, "word": ghost.word }))
                    }
                    "typing_assist_correct" => engine
                        .correct(&text_of(&args, "word"), &text_of(&args, "previous"))
                        .map_or(Value::Null, Value::String),
                    "typing_assist_learn" => {
                        engine.learn(&text_of(&args, "previous"), &text_of(&args, "word"));
                        Value::Null
                    }
                    "typing_assist_undo_correct" => {
                        engine.undo_correct(&text_of(&args, "previous"), &text_of(&args, "original"));
                        Value::Null
                    }
                    "typing_assist_flush" => {
                        engine.flush();
                        Value::Null
                    }
                    other => return Err(format!("`{other}` is not a typing command.")),
                })
            };
            tokio::task::spawn_blocking(work).await?.map_err(|e| anyhow!(e))
        })
        .await
        .map_err(|error| error.to_string())
    }

    /// Quick replies to `{threadId, runId}`: on the quick-reply model when one
    /// is picked, else on the local one; never on the chat's own model, which
    /// nobody chose for this.
    async fn quick_replies(&self, args: &Value) -> Result<Value, String> {
        let (thread, run) = (text_of(args, "threadId"), text_of(args, "runId"));
        let prefs = self.call("client_prefs_get", json!({})).await?;
        let saved: Value = prefs["values"][REFINE_PREFS]
            .as_str()
            .and_then(|saved| serde_json::from_str(saved).ok())
            .unwrap_or_default();
        let part = |key: &str| saved["state"][key].as_str().unwrap_or_default().trim().to_string();
        let pick = part("replySuggestModel");
        if !pick.is_empty() {
            let registry = self.inner.registry.clone();
            let replies = self
                .on_engine(async move {
                    native::engine_suggest_with(registry, thread, pick, run, TurnValues::default())
                        .await
                        .map_err(|e| anyhow!(e))
                })
                .await
                .map_err(|error| error.to_string())?;
            return Ok(json!(replies));
        }
        let (llama, model) = (part("llamaDir"), part("modelPath"));
        if llama.is_empty() || model.is_empty() {
            return Ok(json!([]));
        }
        let chat = self.call("thread_load", json!({ "threadId": thread })).await?;
        let Some((said, reply)) = last_exchange(&chat) else {
            return Ok(json!([]));
        };
        let device = part("device");
        let format = part("chatFormat");
        let config = json!({
            "llamaDir": llama, "modelPath": model,
            "device": if device.is_empty() { "gpu" } else { &device },
            "chatFormat": if format.is_empty() { "auto" } else { &format },
        });
        let args = json!({
            "requestId": format!("suggest_{thread}_{run}"), "userText": said, "text": reply,
            "config": config, "threadId": thread, "runId": run,
        });
        self.call("prompt_refine_suggest", args).await
    }

    /// `{workspaceRoot, selection, runId}`: the pick must still be set up; it
    /// never falls back to another model.
    async fn write_starters(&self, args: &Value) -> Result<Value, String> {
        let (config, model) = self.model_config(text_of(args, "selection")).await?;
        let args = json!({
            "config": config, "model": model,
            "workspaceRoot": args["workspaceRoot"], "runId": args["runId"],
        });
        self.call("starter_prompts_generate", args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_exchange_is_the_last_words_of_each_side() {
        let chat = json!({ "messages": [
            { "role": "user", "content": "first" },
            { "role": "assistant", "content": "answer one" },
            { "role": "user", "content": "<aurora_image media_type=\"image/png\">aGk=</aurora_image> look" },
            { "role": "assistant", "content": "" },
            { "role": "assistant", "content": "answer two" },
            { "role": "tool", "content": "x" },
        ] });
        assert_eq!(last_exchange(&chat), Some(("look".into(), "answer two".into())));
        assert_eq!(last_exchange(&json!({ "messages": [{ "role": "user", "content": "hi" }] })), None);
    }
}
