//! `browser_conditions`: how the page is run — the network, colour scheme,
//! language and time zone.
use super::super::NativeBrowser;
use super::{page, text_arg};
use async_trait::async_trait;
use aurora_lib::native::{ToolContext, ToolError, ToolExecutor, ToolSchema};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct Conditions(pub Arc<NativeBrowser>);

/// The DevTools calls for what was asked, and what to say was set.
fn calls(input: &Value) -> Result<(Vec<(&'static str, Value)>, Vec<String>), ToolError> {
    let (mut calls, mut said) = (Vec::new(), Vec::new());
    let reset = input["reset"] == true;
    let network = text_arg(input, "network").or(reset.then_some("normal"));
    if let Some(network) = network {
        // Bytes a second; -1 is no limit. "slow" is a poor mobile link.
        let (offline, latency, down, up) = match network {
            "offline" => (true, 0, -1, -1),
            "slow" => (false, 400, 50_000, 20_000),
            "normal" => (false, 0, -1, -1),
            other => return Err(ToolError::InvalidInput(format!("`network` is offline, slow or normal, not {other}"))),
        };
        calls.push(("Network.emulateNetworkConditions", json!({ "offline": offline, "latency": latency, "downloadThroughput": down, "uploadThroughput": up })));
        said.push(format!("network {network}"));
    }
    if let Some(scheme) = text_arg(input, "color_scheme") {
        calls.push(("Emulation.setEmulatedMedia", json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] })));
        said.push(format!("{scheme} colour scheme"));
    } else if reset {
        calls.push(("Emulation.setEmulatedMedia", json!({ "media": "", "features": [] })));
    }
    let locale = text_arg(input, "locale");
    if locale.is_some() || reset {
        calls.push(("Emulation.setLocaleOverride", json!({ "locale": locale.unwrap_or("") })));
        said.extend(locale.map(|l| format!("language {l}")));
    }
    let zone = text_arg(input, "timezone");
    if zone.is_some() || reset {
        calls.push(("Emulation.setTimezoneOverride", json!({ "timezoneId": zone.unwrap_or("") })));
        said.extend(zone.map(|z| format!("time zone {z}")));
    }
    if calls.is_empty() {
        return Err(ToolError::InvalidInput("give at least one of network, color_scheme, locale, timezone or reset".into()));
    }
    Ok((calls, said))
}

#[async_trait]
impl ToolExecutor for Conditions {
    fn name(&self) -> &str {
        "browser_conditions"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "browser_conditions".into(),
            description: "Run the page under other conditions: a slow or missing network, dark or light, another language or time zone. They stay until changed or `reset`. Reload to see a page load under them. Screen size is browser_set_viewport.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "network": { "type": "string", "enum": ["offline", "slow", "normal"] },
                    "color_scheme": { "type": "string", "enum": ["dark", "light"] },
                    "locale": { "type": "string", "description": "Such as de-DE." },
                    "timezone": { "type": "string", "description": "Such as Asia/Dhaka." },
                    "reset": { "type": "boolean", "description": "Everything back to normal." }
                }
            }),
        }
    }

    async fn execute(&self, input: Value, _context: &ToolContext) -> Result<String, ToolError> {
        let page = page(&self.0)?;
        let (calls, said) = calls(&input)?;
        for (method, params) in calls {
            page.devtools(method, params).await.map_err(|e| ToolError::Execution(format!("{method}: {e}")))?;
        }
        Ok(if said.is_empty() { "Conditions are back to normal.".into() } else { format!("Now: {}.", said.join(", ")) })
    }
}
