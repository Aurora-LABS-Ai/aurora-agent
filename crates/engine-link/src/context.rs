//! How full a chat's context is, for the ring by the message box: read from
//! the saved chat ([`CONTEXT`]), and as each request of a running reply
//! reports ([`EVENT`]). Both say `{used, input, cacheRead, cacheWrite, output,
//! estimated}`; `used` is today's measure, everything the last request held
//! and wrote.

use aurora_lib::native::Message;
use serde_json::{json, Value};

pub const CONTEXT: &str = "native_context";
/// The host event: the same fields, with `threadId`.
pub const EVENT: &str = "native_usage";

fn reading(input: u64, cache_read: u64, cache_write: u64, output: u64, estimated: bool) -> Value {
    json!({
        "used": input + cache_read + cache_write + output,
        "input": input,
        "cacheRead": cache_read,
        "cacheWrite": cache_write,
        "output": output,
        "estimated": estimated,
    })
}

/// The last request the saved chat measured; null for a chat with none.
pub fn saved(messages: &[Message]) -> Value {
    messages.iter().rev().find_map(|m| m.usage.as_ref()).map_or(Value::Null, |usage| {
        // Through JSON: the counts are the engine's own, by their wire names.
        serde_json::to_value(usage).map_or(Value::Null, |usage| of(&usage))
    })
}

fn of(usage: &Value) -> Value {
    let count = |name: &str| usage[name].as_u64().unwrap_or(0);
    reading(
        count("input_tokens"),
        count("cache_read_input_tokens"),
        count("cache_creation_input_tokens"),
        count("output_tokens"),
        usage["estimated"] == true,
    )
}

/// What an `agent_event` of chat `chat_id` says about its context, if anything.
pub fn live(chat_id: &str, payload: &Value) -> Option<Value> {
    let event = &payload["event"];
    let mut found = match event["type"].as_str()? {
        "usage" => of(event),
        // The chat was summarised: only the new size is known.
        "compaction_completed" => {
            let after = event["after_tokens"].as_u64()?;
            json!({ "used": after, "estimated": true })
        }
        _ => return None,
    };
    found["threadId"] = chat_id.into();
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn used_is_what_the_request_held_and_wrote() {
        let payload = json!({ "event": { "type": "usage", "input_tokens": 10, "output_tokens": 5,
            "cache_read_input_tokens": 100, "cache_creation_input_tokens": 20 } });
        let found = live("c", &payload).unwrap();
        assert_eq!((&found["used"], &found["threadId"]), (&json!(135), &json!("c")));
        let cut = json!({ "event": { "type": "compaction_completed", "after_tokens": 900 } });
        assert_eq!(live("c", &cut).unwrap()["used"], 900);
        assert_eq!(live("c", &json!({ "event": { "type": "text_delta" } })), None);
    }
}
