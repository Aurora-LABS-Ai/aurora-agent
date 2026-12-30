//! `phone_screen`: look at the phone.
//!
//! - `{}`: a screenshot, the app in front, the coordinate space.
//! - `{"elements": true}`: plus every named or actionable element.
//! - `{"find": "place order"}`: plus only the elements matching.
//! - `{"wait_for": "Order placed"}`: wait until that text is on screen, then look.
//! - `"image": false` with any of them: the text without the picture.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{connect, element_block, fail, flag_arg, ms_arg, phone_name, picture, text_arg, Activity};
use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor};
use crate::phone::ui;

pub struct PhoneScreenTool;

#[async_trait]
impl ToolExecutor for PhoneScreenTool {
    fn name(&self) -> &str {
        "phone_screen"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.name().into(),
            description: "Look at the Android phone: a screenshot (at most 1568 px on its long side; its pixels are the x, y phone_touch takes), the app in front, and optionally the elements on screen with their positions. `{}` looks. `elements: true` lists every named or actionable element; `find` lists only those whose text, description or id contains the words. `wait_for` waits until that text is on screen (up to timeout_ms) before looking. `image: false` returns the text without the picture. Reading elements takes a few seconds; a plain screenshot a fraction of one.".into(),
            input_schema: json!({"type": "object", "properties": {
                "elements": {"type": "boolean", "description": "Also list the elements on screen."},
                "find": {"type": "string", "description": "List only elements matching these words."},
                "wait_for": {"type": "string", "description": "Wait until this text is on screen, then look."},
                "timeout_ms": {"type": "integer", "minimum": 500, "maximum": 60000, "description": "With wait_for. Default 10000."},
                "image": {"type": "boolean", "description": "Include the screenshot. Default true."},
                "device": {"type": "string", "description": "Which running phone (name or serial). Default: the current one."}
            }}),
        }
    }

    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        ctx.bail_if_cancelled()?;
        let (device, note) = connect(&input).await?;
        let _activity = Activity::start("phone_screen");
        let mut sections: Vec<String> = Vec::new();
        if let Some(note) = note {
            sections.push(note);
        }

        let mut elements: Option<Vec<ui::Element>> = None;
        if let Some(wanted) = text_arg(&input, "wait_for") {
            let limit = ms_arg(&input, "timeout_ms", 10_000, 60_000)?.max(Duration::from_millis(500));
            let started = Instant::now();
            let mut last_error = None;
            loop {
                ctx.bail_if_cancelled()?;
                match device.elements().await {
                    Ok(list) if !ui::find(&list, wanted).is_empty() => {
                        sections.push(format!("\"{wanted}\" appeared after {:.1} s.", started.elapsed().as_secs_f32()));
                        elements = Some(list);
                        break;
                    }
                    Ok(list) => elements = Some(list),
                    Err(error) => last_error = Some(error),
                }
                if started.elapsed() >= limit {
                    sections.push(format!(
                        "\"{wanted}\" did NOT appear within {:.1} s; this is the screen as it is now.{}",
                        limit.as_secs_f32(),
                        last_error.map(|e| format!(" ({e})")).unwrap_or_default()
                    ));
                    break;
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }

        let find = text_arg(&input, "find");
        if find.is_some() || flag_arg(&input, "elements") {
            if elements.is_none() {
                match device.elements().await {
                    Ok(list) => elements = Some(list),
                    Err(error) => sections.push(error),
                }
            }
        }

        let with_image = input.get("image").and_then(Value::as_bool).unwrap_or(true);
        let shot = device.screenshot().await.map_err(fail)?;
        let geometry = shot.geometry;
        if let Some(list) = &elements {
            if let Some(words) = find {
                let hits = ui::find(list, words);
                if hits.is_empty() {
                    let named: Vec<String> = list.iter().filter(|e| !e.label.is_empty()).take(25).map(|e| format!("\"{}\"", e.label)).collect();
                    sections.push(format!(
                        "Nothing on screen matches \"{words}\". Named elements on screen: {}.",
                        if named.is_empty() { "none".to_string() } else { named.join(", ") }
                    ));
                } else {
                    sections.push(element_block(&hits, &geometry, &format!("Matching \"{words}\"")));
                }
            } else if flag_arg(&input, "elements") {
                let all: Vec<&ui::Element> = list.iter().collect();
                sections.push(element_block(&all, &geometry, "Elements"));
            }
        }

        let tail = if sections.is_empty() { String::new() } else { format!("\n\n{}", sections.join("\n\n")) };
        if with_image {
            Ok(picture(&device, shot, ctx, &tail).await)
        } else {
            let app = device.foreground().await.map(|a| format!(" · {a}")).unwrap_or_default();
            Ok(format!(
                "{}{app} · screen {}×{}{tail}",
                phone_name(&device),
                geometry.screen_w,
                geometry.screen_h
            ))
        }
    }
}
