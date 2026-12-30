//! `phone_keys`: the keyboard and the phone's buttons.
//!
//! In order, whichever are given: `clear` empties the focused field, `text`
//! types into it, `key` presses one key (back, home, enter…).

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{common_properties, connect, fail, flag_arg, maybe_see, text_arg, Activity};
use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor};
use crate::phone::device::{TypedVia, KEY_NAMES};

pub struct PhoneKeysTool;

fn no_focus(what: &str) -> String {
    format!(
        "No text field has focus, so there was nothing to {what} (the text went nowhere). A keyboard closed by Enter or Back takes the focus with it. Tap the field first: phone_touch {{\"target\": \"<the field's label>\"}}."
    )
}

#[async_trait]
impl ToolExecutor for PhoneKeysTool {
    fn name(&self) -> &str {
        "phone_keys"
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn schema(&self) -> ToolSchema {
        let keys: Vec<&str> = KEY_NAMES.iter().map(|(name, _)| *name).collect();
        let mut props = common_properties();
        props.insert("text".into(), json!({"type": "string", "description": "Type this into the focused field (tap the field first)."}));
        props.insert("key".into(), json!({"type": "string", "enum": keys, "description": "Press one key, after any text."}));
        props.insert("clear".into(), json!({"type": "boolean", "description": "Empty the focused field before typing."}));
        ToolSchema {
            name: self.name().into(),
            description: "Type on the Android phone or press its keys. `text` types into the focused field (tap it with phone_touch first); `clear: true` empties the field first; `key` presses back, home, recents, enter, delete and the like, after any text. `see: true` returns a screenshot after.".into(),
            input_schema: json!({"type": "object", "properties": Value::Object(props)}),
        }
    }

    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        ctx.bail_if_cancelled()?;
        // `text` is NOT trimmed: a leading space can be what was meant.
        let text = input.get("text").and_then(Value::as_str).filter(|t| !t.is_empty());
        let key = text_arg(&input, "key");
        let clear = flag_arg(&input, "clear");
        if text.is_none() && key.is_none() && !clear {
            return Err(ToolError::InvalidInput("Send `text` to type, `key` to press, or `clear: true`. Nothing was typed.".into()));
        }
        let (device, picked) = connect(&input).await?;
        let _activity = Activity::start("phone_keys");
        let mut said: Vec<String> = picked.into_iter().collect();
        if clear {
            // Only a focused field can be cleared. Without one the deletes
            // would land on nothing (or on the previous screen), and saying
            // "cleared" would be false. Seen live: after Enter closed the
            // keyboard, "cleared" and "typed" were both reported and the box
            // still held the old words.
            let elements = device.elements().await.map_err(fail)?;
            let Some(field) = crate::phone::ui::focused_field(&elements) else {
                return Err(fail(no_focus("clear")));
            };
            device.clear_field(field.label.chars().count() + 4).await.map_err(fail)?;
            said.push("Cleared the field.".into());
        }
        if let Some(text) = text {
            let via = device.type_text(text).await.map_err(fail)?;
            let shown: String = text.chars().take(60).collect();
            let more = if text.chars().count() > 60 { "…" } else { "" };
            said.push(match via {
                TypedVia::Keys => format!("Typed \"{shown}{more}\"."),
                TypedVia::AdbKeyboard => format!(
                    "Typed \"{shown}{more}\" through ADBKeyBoard (text outside plain English needs it; the phone's own keyboard was switched back)."
                ),
                TypedVia::PasteMenu => format!(
                    "Pasted \"{shown}{more}\" with the field's Paste button (ADBKeyBoard could not be installed; the clipboard now holds this text)."
                ),
            });
            // Read the field back, as browser_fill does: what it holds now is
            // the result, not that keys were sent.
            said.push(match device.elements().await {
                Ok(list) => match crate::phone::ui::focused_field(&list) {
                    Some(field) => format!("The field now reads \"{}\".", field.label),
                    None => format!("WARNING: {}", no_focus("type into")),
                },
                Err(error) => format!("(Could not read the field back: {error})"),
            });
        }
        if let Some(key) = key {
            device.key(key).await.map_err(fail)?;
            said.push(format!("Pressed {key}."));
        }
        maybe_see(&device, &input, ctx, &said.join(" ")).await
    }
}
