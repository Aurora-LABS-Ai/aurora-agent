//! `browser_handoff`: the steps that are the person's — signing in, a code, a
//! captcha. The page is shown to them with the reason.
use super::super::{Ask, NativeBrowser};
use super::{page, text_arg};
use async_trait::async_trait;
use aurora_lib::native::{ToolContext, ToolError, ToolExecutor, ToolSchema};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct Handoff(pub Arc<NativeBrowser>);

#[async_trait]
impl ToolExecutor for Handoff {
    fn name(&self) -> &str {
        "browser_handoff"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "browser_handoff".into(),
            description: "Ask the person to do a step on the page that must be theirs: signing in, a one-time code, a captcha, a payment. Never type their password or solve a captcha yourself. Shows them the page with your reason; then end your turn and wait for them. Once they are signed in the page holds their account: act only as the task needs, and do not read out credentials.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["reason"],
                "properties": { "reason": { "type": "string", "description": "What they need to do, in one short sentence." } }
            }),
        }
    }

    async fn execute(&self, input: Value, _context: &ToolContext) -> Result<String, ToolError> {
        page(&self.0)?;
        let reason = text_arg(&input, "reason").ok_or_else(|| ToolError::InvalidInput("`reason` is required".into()))?;
        self.0.ask(Ask::Handoff(reason.chars().take(200).collect()));
        Ok("The person has been shown the page and your reason. Stop here and wait for them to say they are done.".into())
    }
}
