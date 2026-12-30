//! The two side tasks today's window runs on a model the person named:
//! a chat's title (`hooks/conversation/send/title.ts`) and the prompt
//! rewriter on a provider's model. The settings and keys stay here; the
//! message box only names the model.

use anyhow::anyhow;
use aurora_host::Host as _;
use aurora_lib::native;
use serde_json::{json, Value};

use crate::EngineLink;

/// The command the message box calls: `{requestId, text, selection}`.
pub(crate) const REFINE_CLOUD: &str = "native_refine_cloud";

/// Where a title comes from, as the saved settings say.
#[derive(Debug, PartialEq)]
enum Maker {
    Off,
    /// The llama.cpp model on this PC, and the refine config to run it with.
    Local(Value),
    /// One of the configured models, `provider:model`.
    Model(String),
    /// A bare OpenAI-compatible address.
    Endpoint { base_url: String, api_key: String, model: String },
}

/// `settings`: `get_app_settings`. `refine`: the saved prompt-refine choices
/// (`aurora-agent-window-refine`), which hold the llama.cpp folder the local
/// title model runs in.
fn maker(settings: &Value, refine: Option<&Value>) -> Maker {
    let text = |key: &str| settings[key].as_str().unwrap_or_default().trim().to_string();
    let mode = match text("titleMakerMode").as_str() {
        mode @ ("off" | "local" | "cloud") => mode.to_string(),
        // Saved before there was a mode: on meant the endpoint.
        _ if settings["titleMakerEnabled"] == true => "cloud".into(),
        _ => "off".into(),
    };
    match mode.as_str() {
        "local" => {
            let state = refine.map(|saved| &saved["state"]).unwrap_or(&Value::Null);
            let part = |key: &str| state[key].as_str().unwrap_or_default().trim().to_string();
            let own = text("titleMakerLocalModel");
            let model = if own.is_empty() { part("modelPath") } else { own.clone() };
            if part("llamaDir").is_empty() || model.is_empty() {
                return Maker::Off;
            }
            let format = if own.is_empty() {
                part("chatFormat")
            } else {
                text("titleMakerLocalChatFormat")
            };
            let device = part("device");
            Maker::Local(json!({
                "llamaDir": part("llamaDir"),
                "modelPath": model,
                "device": if device.is_empty() { "gpu".into() } else { device },
                "chatFormat": if format.is_empty() { "auto".into() } else { format },
            }))
        }
        "cloud" if !text("titleMakerCloudModel").is_empty() => {
            Maker::Model(text("titleMakerCloudModel"))
        }
        "cloud" => {
            let (base_url, model) = (text("titleMakerBaseUrl"), text("titleMakerModel"));
            if base_url.is_empty() || model.is_empty() {
                return Maker::Off;
            }
            Maker::Endpoint { base_url, api_key: text("titleMakerApiKey"), model }
        }
        _ => Maker::Off,
    }
}

/// The words of the first message a person wrote in a saved chat.
fn first_words(chat: &Value) -> Option<String> {
    chat["messages"]
        .as_array()?
        .iter()
        .find(|message| message["role"] == "user")
        .and_then(|message| message["content"].as_str())
        .map(native::strip_aurora_image_blocks)
        .map(|words| words.trim().to_string())
        .filter(|words| !words.is_empty())
}

impl EngineLink {
    /// Name a chat with the title maker: from `message`, or (`None`, the
    /// chat menu) from the chat's first one. `Ok(None)`: Chat titles is off.
    pub async fn make_title(
        &self,
        chat_id: &str,
        message: Option<String>,
    ) -> Result<Option<String>, String> {
        let settings = self.call("get_app_settings", json!({})).await?;
        let prefs = self.call("client_prefs_get", json!({})).await?;
        let refine = prefs["values"]["aurora-agent-window-refine"]
            .as_str()
            .and_then(|saved| serde_json::from_str::<Value>(saved).ok());
        let maker = maker(&settings, refine.as_ref());
        if maker == Maker::Off {
            return Ok(None);
        }
        let message = match message {
            Some(message) => message,
            None => {
                let chat = self.call("thread_load", json!({ "threadId": chat_id })).await?;
                first_words(&chat).ok_or("This chat has no message to name it from.")?
            }
        };
        let title = match maker {
            Maker::Off => return Ok(None),
            Maker::Local(config) => {
                let args = json!({ "requestId": format!("title_{chat_id}"), "text": message, "config": config });
                self.call("prompt_refine_title", args).await?
            }
            Maker::Model(selection) => {
                let (config, model) = self.model_config(selection).await?;
                let args = json!({ "config": config, "model": model, "userMessage": message, "threadId": chat_id });
                self.call("generate_thread_title_cloud", args).await?
            }
            Maker::Endpoint { base_url, api_key, model } => {
                let key = Some(api_key).filter(|key| !key.is_empty());
                let args = json!({ "baseUrl": base_url, "apiKey": key, "model": model, "userMessage": message });
                self.call("generate_thread_title", args).await?
            }
        };
        let title = title.as_str().map(str::trim).unwrap_or_default().to_string();
        if title.is_empty() {
            return Err("The title maker gave nothing.".into());
        }
        self.call("thread_update_title", json!({ "threadId": chat_id, "title": title }))
            .await?;
        Ok(Some(title))
    }

    pub(crate) async fn model_config(&self, selection: String) -> Result<(Value, String), String> {
        let registry = self.inner.registry.clone();
        self.on_engine(async move {
            let (config, model) = native::saved_model_config(&registry, selection)
                .await
                .map_err(|error| anyhow!(error))?;
            Ok((serde_json::to_value(config)?, model))
        })
        .await
        .map_err(|error| error.to_string())
    }

    /// Rewrite the box's words on a provider's model.
    pub(crate) async fn refine_cloud(&self, args: Value) -> Result<Value, String> {
        let selection = args["selection"].as_str().unwrap_or_default().to_string();
        let (config, model) = self.model_config(selection).await?;
        let args = json!({
            "requestId": args["requestId"], "text": args["text"],
            "config": config, "model": model,
        });
        self.call("prompt_refine_cloud", args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_settings_say_where_a_title_comes_from() {
        let none = json!({});
        assert_eq!(maker(&none, None), Maker::Off);
        // Saved before there was a mode.
        let old = json!({ "titleMakerEnabled": true, "titleMakerBaseUrl": "http://x/v1", "titleMakerModel": "m" });
        assert!(matches!(maker(&old, None), Maker::Endpoint { .. }));
        let off = json!({ "titleMakerEnabled": true, "titleMakerMode": "off" });
        assert_eq!(maker(&off, None), Maker::Off);
        let picked = json!({ "titleMakerMode": "cloud", "titleMakerCloudModel": "oa:gpt" });
        assert_eq!(maker(&picked, None), Maker::Model("oa:gpt".into()));
        assert_eq!(maker(&json!({ "titleMakerMode": "cloud" }), None), Maker::Off);

        let local = json!({ "titleMakerMode": "local" });
        assert_eq!(maker(&local, None), Maker::Off);
        let refine = json!({ "state": { "llamaDir": "C:/llama", "modelPath": "C:/m.gguf", "device": "cpu" } });
        let Maker::Local(config) = maker(&local, Some(&refine)) else {
            panic!("local");
        };
        assert_eq!(
            config,
            json!({ "llamaDir": "C:/llama", "modelPath": "C:/m.gguf", "device": "cpu", "chatFormat": "auto" })
        );
    }

    #[test]
    fn a_title_is_made_from_the_first_words_a_person_wrote() {
        let chat = json!({ "messages": [
            { "role": "system", "content": "rules" },
            { "role": "user", "content": "<aurora_image media_type=\"image/png\">aGk=</aurora_image> fix this" },
            { "role": "user", "content": "later" },
        ] });
        assert_eq!(first_words(&chat).as_deref(), Some("fix this"));
        assert_eq!(first_words(&json!({ "messages": [] })), None);
    }
}
