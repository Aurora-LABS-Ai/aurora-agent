//! What an approval says, worked out as `ApprovalBar.tsx` does.

use serde_json::Value;

/// The arguments on one line: `key: value  ·  key: value`.
pub(crate) fn preview(input: &str) -> String {
    match serde_json::from_str::<Value>(input) {
        Ok(Value::Object(fields)) => fields
            .iter()
            .map(|(key, value)| format!("{key}: {}", plain(value)))
            .collect::<Vec<_>>()
            .join("  ·  "),
        _ => squeezed(input),
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => squeezed(text),
        other => squeezed(&other.to_string()),
    }
}

/// Runs of spaces and line breaks as one space: the preview is one line.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Commands and deletion get a caution. `name` is the tool's own name; without
/// it the row label the engine gave (`Run`, `Delete`…) says the same.
pub(crate) fn high_risk(name: Option<&str>, label: &str) -> bool {
    match name {
        Some(name) => name.starts_with("shell_") || name == "delete_path",
        None => matches!(label, "Run" | "Delete" | "Stop" | "Output"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_keeps_the_order_the_model_wrote() {
        let input = r#"{"command": "cargo test\n  --lib", "cwd": "src", "timeout": 5, "env": {"A": "1"}}"#;
        assert_eq!(
            preview(input),
            r#"command: cargo test --lib  ·  cwd: src  ·  timeout: 5  ·  env: {"A":"1"}"#
        );
        assert_eq!(preview("{}"), "");
        assert_eq!(preview("not   json\nat all"), "not json at all");
    }

    #[test]
    fn commands_and_deletion_are_high_risk() {
        assert!(high_risk(Some("shell_execute"), "Run"));
        assert!(high_risk(Some("delete_path"), "Delete"));
        assert!(!high_risk(Some("file_write"), "Write"));
        assert!(!high_risk(Some("mcp_x_run"), "MCP"));
        assert!(high_risk(None, "Run"));
        assert!(!high_risk(None, "Read"));
    }
}
