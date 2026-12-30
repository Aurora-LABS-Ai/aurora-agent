//! Fixed native invocation envelope. Sessions retain the provider-issued call;
//! the runtime executes and presents its underlying operation with the same id.
use super::catalog::ToolCatalog;
use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor, ToolInvocation};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::sync::Arc;

/// The tool a `call_tool` input names, and the arguments it carries.
///
/// The schema is `{"name", "arguments": {…}}`, and three other shapes mean the
/// same call beyond doubt. Refusing them cost a full request each time, on the
/// strongest models as well (Opus 5.5 four times and Sonnet 5.5 once in the
/// chats of October–November 2026, GLM twice):
///
/// - `{"name", "expression": …}`: the tool's arguments written beside the name.
/// - `{"name", "arguments": {}, "expression": …}`: both, with nothing named twice.
/// - `{"arguments": {"name", "arguments": {…}}}`: the whole call one level down.
///
/// A name with nothing else is still refused: an empty `arguments` is how a
/// call says "no arguments", and a bare name is more often a call that lost
/// its second half on the way (a gateway that folded the arguments into the
/// name string).
fn target(input: &Value) -> Result<(&str, Cow<'_, Value>), String> {
    let fields = input.as_object().ok_or("the input is not an object")?;
    let fields = match fields.get("arguments").and_then(Value::as_object) {
        Some(inner)
            if fields.len() == 1
                && inner.get("name").is_some_and(Value::is_string)
                && inner.get("arguments").is_some_and(Value::is_object) =>
        {
            inner
        }
        _ => fields,
    };
    let name = match fields.get("name") {
        Some(Value::String(name)) => name.as_str(),
        Some(_) => return Err("`name` must be a string".into()),
        None => return Err("missing field `name`".into()),
    };
    let arguments = match fields.get("arguments") {
        Some(arguments @ Value::Object(_)) => Some(arguments),
        Some(_) => return Err("`arguments` must be an object".into()),
        None => None,
    };
    let beside = || {
        fields
            .iter()
            .filter(|(key, _)| key.as_str() != "name" && key.as_str() != "arguments")
    };
    if beside().next().is_none() {
        return arguments
            .map(|arguments| (name, Cow::Borrowed(arguments)))
            .ok_or_else(|| "missing field `arguments`".to_string());
    }
    let mut merged = arguments
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (key, value) in beside() {
        if merged.contains_key(key) {
            return Err(format!(
                "`{key}` is given both beside `arguments` and inside it; send it once, inside `arguments`"
            ));
        }
        merged.insert(key.clone(), value.clone());
    }
    Ok((name, Cow::Owned(Value::Object(merged))))
}

/// Display-only projection for live events and reopened JSONL sessions.
/// Never use this projection to authorize or execute a call.
///
/// Reads the input exactly as execution does ([`target`]), so a call that ran
/// is drawn under its own tool on reload whichever shape it was sent in.
pub fn call_identity<'a>(name: &'a str, input: &'a Value) -> (&'a str, Cow<'a, Value>) {
    if name == "call_tool" {
        if let Ok((target, arguments)) = target(input) {
            if !target.is_empty() && !super::TOOL_NAMES.contains(&target) {
                return (target, arguments);
            }
        }
    }
    (name, Cow::Borrowed(input))
}

pub(super) struct CallToolExecutor {
    catalog: Arc<ToolCatalog>,
}
impl CallToolExecutor {
    pub fn new(catalog: Arc<ToolCatalog>) -> Self {
        Self { catalog }
    }
    fn resolve(&self, input: &Value) -> Result<ToolInvocation, ToolError> {
        let (name, arguments) = target(input).map_err(|detail| {
            ToolError::InvalidInput(format!(
                "call_tool expects {{\"name\":\"tool_name\",\"arguments\":{{...}}}}: {detail}"
            ))
        })?;
        if name.trim().is_empty() || super::TOOL_NAMES.contains(&name) {
            return Err(ToolError::InvalidInput("call_tool requires an optional tool name returned by tool_search; wrapper recursion is not allowed.".into()));
        }
        let input = arguments.into_owned();
        Ok(ToolInvocation {
            executor: self.catalog.get(name, &input)?,
            input,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(input: Value) -> Result<(String, Value), String> {
        target(&input).map(|(name, arguments)| (name.to_string(), arguments.into_owned()))
    }

    #[test]
    fn the_documented_shape_is_read_as_before() {
        assert_eq!(
            read(json!({"name": "browser_view", "arguments": {"query": "copy"}})),
            Ok(("browser_view".into(), json!({"query": "copy"})))
        );
        assert_eq!(
            read(json!({"name": "browser_status", "arguments": {}})),
            Ok(("browser_status".into(), json!({})))
        );
    }

    #[test]
    fn arguments_written_beside_the_name_are_the_arguments() {
        // Opus 5.5, thread 6c4bfd93: `unknown field `expression``.
        assert_eq!(
            read(json!({"name": "browser_evaluate", "expression": "return 1"})),
            Ok(("browser_evaluate".into(), json!({"expression": "return 1"})))
        );
        assert_eq!(
            read(json!({"name": "browser_evaluate", "expression": "return 1", "arguments": {}})),
            Ok(("browser_evaluate".into(), json!({"expression": "return 1"})))
        );
        assert_eq!(
            read(json!({"name": "t", "arguments": {"a": 1}, "b": 2})),
            Ok(("t".into(), json!({"a": 1, "b": 2})))
        );
    }

    #[test]
    fn a_call_sent_one_level_down_is_unwrapped() {
        // GLM 5.3 over Modal: `missing field `name``.
        assert_eq!(
            read(json!({"arguments": {"name": "team_message", "arguments": {"to": "lead"}}})),
            Ok(("team_message".into(), json!({"to": "lead"})))
        );
    }

    #[test]
    fn what_cannot_be_read_one_way_is_still_refused() {
        // A bare name: more often a call that lost its arguments than one with none.
        assert_eq!(read(json!({"name": "browser_view"})), Err("missing field `arguments`".into()));
        assert_eq!(read(json!({"arguments": {"query": "x"}})), Err("missing field `name`".into()));
        assert!(read(json!({"name": "t", "arguments": {"a": 1}, "a": 2}))
            .unwrap_err()
            .contains("both beside `arguments` and inside it"));
        assert!(read(json!({"name": "t", "arguments": "{}"})).is_err());
        assert!(read(json!("browser_view")).is_err());
    }

    #[test]
    fn a_reopened_chat_names_the_tool_whichever_shape_ran() {
        let flat = json!({"name": "browser_evaluate", "expression": "return 1"});
        let (name, arguments) = call_identity("call_tool", &flat);
        assert_eq!(name, "browser_evaluate");
        assert_eq!(arguments.as_ref(), &json!({"expression": "return 1"}));
        // Not a forwarding call, or one naming the wrappers themselves: as sent.
        let direct = json!({"path": ["a.rs"]});
        assert_eq!(call_identity("file_read", &direct).0, "file_read");
        let nested = json!({"name": "call_tool", "arguments": {}});
        assert_eq!(call_identity("call_tool", &nested).0, "call_tool");
    }
}
#[async_trait]
impl ToolExecutor for CallToolExecutor {
    fn name(&self) -> &str {
        "call_tool"
    }
    fn schema(&self) -> ToolSchema {
        ToolSchema { name: self.name().into(),
            description: "Execute an optional tool described by tool_search. Pass its exact name and an arguments object matching the returned parameters. The actual tool's mode restrictions, permissions, timeout, and cancellation still apply. Call core tools directly. If a schema is missing from context, retrieve it with tool_search.".into(),
            input_schema: json!({"type":"object", "properties": {
                "name": {"type":"string", "description":"Exact optional tool name returned by tool_search."},
                "arguments": {"type":"object", "additionalProperties":true, "description":"Arguments matching that tool's parameters; use {} for no arguments."}
            }, "required":["name","arguments"], "additionalProperties":false}),
        }
    }
    fn resolve_call(&self, input: &Value) -> Option<Result<ToolInvocation, ToolError>> {
        Some(self.resolve(input))
    }
    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        ctx.bail_if_cancelled()?;
        let resolved = self.resolve(&input)?;
        resolved.executor.execute(resolved.input, ctx).await
    }
}
