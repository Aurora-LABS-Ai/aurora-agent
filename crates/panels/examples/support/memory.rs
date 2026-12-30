//! Made-up facts for the Memory pictures.
use aurora_host::FakeHost;
use serde_json::{json, Value};

pub fn register(host: &FakeHost, state: &str) {
    let texts = [
        "Prefers short, plain replies with a clear next step.",
        "Uses pnpm, never npm, in every project.",
        "The release notes live in docs/releases and are written before the version is tagged, one file per release.",
    ];
    let facts: Vec<Value> = (0..7)
        .map(|i| {
            let source = if i % 2 == 0 { Some("release") } else { None };
            json!({
                "id": format!("f{i}"), "text": texts[i % texts.len()], "pinned": i == 0,
                "sourceChatId": source,
                "createdAt": "2026-09-20 10:00:00", "updatedAt": "2026-09-20 10:00:00"
            })
        })
        .collect();
    let empty = state == "memory-empty";
    host.answer(
        "chat_memory_list_facts",
        if empty {
            json!([])
        } else {
            Value::Array(facts)
        },
    );
    host.answer(
        "chat_memory_stats",
        json!({"indexedChats": 128, "facts": if empty { 0 } else { 7 }}),
    );
    if state == "memory-error" {
        host.fail(
            "chat_memory_list_facts",
            "Could not open the memory database: database disk image is malformed",
        );
    }
}
