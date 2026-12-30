//! The engine link as the window's [`Host`]: the engine's named commands
//! (`engine/src/host_commands/`) and its events. Arguments and results are
//! never logged; they can hold keys.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::anyhow;
use aurora_host::{async_trait, Host};
use aurora_lib::native;
use serde_json::{json, Value};

use crate::{context, queue, speech_commands, EngineLink};

/// Who listens for which event.
#[derive(Clone, Default)]
pub struct Listeners(Arc<Mutex<HashMap<String, Vec<async_channel::Sender<Value>>>>>);

impl Listeners {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Vec<async_channel::Sender<Value>>>> {
        // The map stays whole if a holder panicked.
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn add(&self, name: &str) -> async_channel::Receiver<Value> {
        let (send, receive) = async_channel::unbounded();
        self.map().entry(name.to_string()).or_default().push(send);
        receive
    }

    pub fn send(&self, name: &str, payload: &Value) {
        if let Some(listeners) = self.map().get_mut(name) {
            listeners.retain(|listener| listener.try_send(payload.clone()).is_ok());
        }
    }
}

#[async_trait]
impl Host for EngineLink {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        let context = self.inner.commands.clone();
        let command = command.to_string();
        // A chat is cut only by `EngineLink::retry`, which keeps a copy of it.
        if command == "agent_rewind_to_user_message" {
            return Err("a chat is only cut by Retry".into());
        }
        if queue::handles(&command) {
            let registry = self.inner.registry.clone();
            return self
                .on_engine(async move {
                    queue::run(&command, args, &registry, &context).await.map_err(|e| anyhow!(e))
                })
                .await
                .map_err(|error| error.to_string());
        }
        if command == context::CONTEXT {
            let (registry, events) = (self.inner.registry.clone(), self.inner.events.clone());
            let chat = args["threadId"].as_str().unwrap_or_default().to_string();
            return self
                .on_engine(async move {
                    // A chat that was never written has no reading.
                    let state = native::thread_load(chat, &registry, &events).await;
                    Ok(state.map(|state| state.map_or(Value::Null, |s| context::saved(&s.messages))))
                })
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string());
        }
        // Skills and rules have no engine command: the window's own code
        // loaded them, so the link reads them with the engine's loaders.
        if command == CATALOG {
            let root = args["root"].as_str().filter(|r| !r.is_empty()).map(str::to_string);
            let global = self.call("get_global_skills_path", Value::Null).await?;
            return self
                .on_engine(async move {
                    let read = move || catalog(root.as_deref(), global.as_str());
                    Ok(tokio::task::spawn_blocking(read).await?)
                })
                .await
                .map_err(|error| error.to_string());
        }
        // Prompt refine on a provider's model: resolved here, keys and all.
        if command == crate::side_model::REFINE_CLOUD {
            return self.refine_cloud(args).await;
        }
        // Typing help, quick replies and starter rows.
        if crate::local_help::handles(&command) {
            return self.local_help(&command, args).await;
        }
        // Voice: the programs that listen and speak.
        if speech_commands::handles(&command) {
            let events = self.inner.events.clone();
            return self
                .on_engine(async move {
                    speech_commands::run(&command, args, events)
                        .await
                        .map_err(|e| anyhow!(e))
                })
                .await
                .map_err(|error| error.to_string());
        }
        self.on_engine(async move {
            native::dispatch(&context, &command, args)
                .await
                .map_err(|error| anyhow!(error.to_string()))
        })
        .await
        .map_err(|error| error.to_string())
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.inner.listeners.add(name)
    }
}

/// `{root}` -> the skills and project rules `/` can attach.
const CATALOG: &str = "native_prompt_catalog";

/// Reads the skill and rule folders: call off the async threads.
fn catalog(root: Option<&str>, global_skills: Option<&str>) -> Value {
    let skills: Vec<Value> = native::load_all_skills(root, global_skills)
        .into_iter()
        .map(|skill| {
            // `<source>:<path>` is how the engine itself names the source.
            let source = skill.storage_key.split(':').next().unwrap_or_default().to_string();
            // A built-in skill has no file: it keeps what the engine says.
            let whole = std::fs::read_to_string(&skill.source_path)
                .ok()
                .and_then(|file| crate::skill_words::long_description(&file));
            json!({
                "storageKey": skill.storage_key,
                "id": skill.id,
                "name": skill.name,
                "description": whole.unwrap_or(skill.description),
                "triggers": skill.triggers,
                "source": source,
                // The file as it is on disk; the storage key is lowercased.
                "path": skill.source_path,
            })
        })
        .collect();
    let rules: Vec<String> = root
        .map(|root| native::load_project_rules(std::path::Path::new(root)))
        .unwrap_or_default()
        .into_iter()
        .map(|rule| rule.filename)
        .collect();
    json!({ "skills": skills, "rules": rules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_reaches_only_its_listeners() {
        let listeners = Listeners::default();
        let first = listeners.add("usage-updated");
        let gone = listeners.add("usage-updated");
        drop(gone);
        listeners.send("other", &Value::from(1));
        listeners.send("usage-updated", &Value::from(2));
        assert_eq!(first.try_recv(), Ok(Value::from(2)));
        assert!(first.try_recv().is_err());
    }

    #[test]
    fn the_catalog_lists_a_projects_skills_and_rules() {
        let project = std::env::temp_dir().join(format!("aurora-catalog-{}", std::process::id()));
        std::fs::create_dir_all(project.join(".aurora/skills/tidy")).unwrap();
        std::fs::write(project.join(".aurora/skills/tidy/SKILL.md"), "---\ndescription: Tidy.\n---\nDo.\n").unwrap();
        std::fs::write(project.join(".aurora/style.md"), "Tabs.\n").unwrap();
        let found = catalog(project.to_str(), None);
        std::fs::remove_dir_all(&project).unwrap();
        assert_eq!(found["rules"], json!(["style.md"]));
        assert_eq!(found["skills"][0]["source"], "workspace");
        assert_eq!(found["skills"][0]["description"], "Tidy.");
    }
}
