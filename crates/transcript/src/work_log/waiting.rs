//! Calls that only wait, and so can be told to stop waiting
//! (`services/tools/stop-waiting.ts`). Nothing they wait on is stopped.

use serde_json::Value;

pub fn is_waiting_call(tool: &str, args: &str) -> bool {
    let args: Value = serde_json::from_str(args).unwrap_or_default();
    let number = |key: &str| args[key].as_f64();
    match tool {
        "shell_read_output" => number("wait_ms").is_some_and(|ms| ms > 0.0),
        "terminal" => {
            number("wait_ms") != Some(0.0)
                && (args["command"].is_string()
                    || args.get("input").is_some()
                    || args.get("keys").is_some())
        }
        "get_task_output" => number("waitMs") != Some(0.0) && args["block"] != false,
        "browser_wait_for" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_waiting_call;

    #[test]
    fn only_calls_that_wait_can_be_cut_short() {
        assert!(is_waiting_call("shell_read_output", r#"{"wait_ms":60000}"#));
        assert!(!is_waiting_call("shell_read_output", r#"{"id":"a"}"#));
        assert!(is_waiting_call("terminal", r#"{"command":"pnpm dev"}"#));
        assert!(!is_waiting_call("terminal", r#"{"command":"ls","wait_ms":0}"#));
        assert!(!is_waiting_call("terminal", r#"{"id":"1"}"#));
        assert!(is_waiting_call("get_task_output", "{}"));
        assert!(!is_waiting_call("get_task_output", r#"{"block":false}"#));
        assert!(is_waiting_call("browser_wait_for", ""));
        assert!(!is_waiting_call("shell_execute", r#"{"command":"ls"}"#));
    }
}
