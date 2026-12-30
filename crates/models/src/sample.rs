//! Made-up providers behind a [`FakeHost`] that keeps what is written to it,
//! for tests and examples. No real account, key or address.

use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use serde_json::{json, Map, Value};

use crate::types::{Model, Provider};

#[derive(Default)]
pub struct Db {
    pub providers: Vec<Value>,
    pub models: Vec<Value>,
    pub settings: Map<String, Value>,
    pub prefs: Map<String, Value>,
}

pub fn provider(id: &str, name: &str, key: &str, custom: bool) -> Value {
    json!(Provider {
        id: id.into(),
        name: name.into(),
        base_url: "https://api.example.test/v1".into(),
        api_key: key.into(),
        provider_type: Some(if custom { "openai".into() } else { id.to_string() }),
        enabled: true,
        is_custom: custom,
        requires_api_key: true,
        context_window: 200_000,
        max_output_tokens: 32_000,
        ..Provider::default()
    })
}

pub fn model(provider_id: &str, key: &str, order: i32) -> Value {
    let mut model = Model::new(provider_id, key);
    model.sort_order = order;
    model.context_window = Some(200_000);
    model.supports_tool_stream = true;
    json!(model)
}

fn upsert(rows: &mut Vec<Value>, row: Value) {
    match rows.iter_mut().find(|r| r["id"] == row["id"]) {
        Some(slot) => *slot = row,
        None => rows.push(row),
    }
}

/// A FakeHost answering the engine commands this package uses, from `db`.
pub fn host(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let host = Arc::new(FakeHost::new());
    let db = Arc::new(Mutex::new(db));
    let on = |name: &str, answer: fn(&mut Db, &Value) -> Value| {
        let db = db.clone();
        host.answer_with(name, move |args| {
            Ok(answer(&mut db.lock().unwrap_or_else(|p| p.into_inner()), args))
        });
    };
    // The engine's catalogue: what a test names by hand, plus a preset for any
    // other shipped (not custom) row, so that sample data is listed the way a
    // real shipped row is. The subscription rows bring their own.
    on("provider_catalog_get_presets", |db, _| {
        let preset = |id: &Value, name: &Value, kind: &str, model: &str| {
            json!({
                "id": id, "name": name, "baseUrl": "https://api.example.test/v1",
                "model": model, "contextWindow": 200000, "maxOutputTokens": 32000,
                "providerType": kind, "requiresApiKey": true, "supportsToolStream": true
            })
        };
        let mut out = vec![
            preset(&json!("deepseek"), &json!("DeepSeek"), "deepseek", "a"),
            preset(&json!("openai-responses"), &json!("OpenAI"), "openai-api", "gpt-made-up"),
        ];
        const SUBSCRIPTIONS: [&str; 8] =
            ["codex", "claude-code", "antigravity", "cursor", "opencode-go", "commandcode", "verda", "agentrouter"];
        for row in &db.providers {
            let id = row["id"].as_str().unwrap_or("");
            let known = SUBSCRIPTIONS.contains(&id)
                || crate::presets::RETIRED.contains(&id)
                || out.iter().any(|p| p["id"] == row["id"]);
            if !known && row["isCustom"] == false {
                let kind = row["providerType"].as_str().unwrap_or("openai").to_string();
                let model = db
                    .models
                    .iter()
                    .find(|m| m["providerId"] == row["id"])
                    .and_then(|m| m["modelKey"].as_str())
                    .unwrap_or("made-up")
                    .to_string();
                out.push(preset(&row["id"], &row["name"], &kind, &model));
            }
        }
        Value::Array(out)
    });
    host.answer("cursor_models_list", json!({"models": []}));
    host.answer("thread_set_model", Value::Null);
    on("get_app_settings", |db, _| Value::Object(db.settings.clone()));
    on("save_app_settings_entries", |db, args| {
        for entry in args["entries"].as_array().into_iter().flatten() {
            if let Some(key) = entry[0].as_str() {
                db.settings.insert(key.to_string(), entry[1].clone());
            }
        }
        Value::Null
    });
    on("has_providers", |db, _| json!(!db.providers.is_empty()));
    on("get_all_providers", |db, _| json!(db.providers));
    on("get_provider", |db, args| {
        db.providers.iter().find(|p| p["id"] == args["id"]).cloned().unwrap_or(Value::Null)
    });
    on("save_provider", |db, args| {
        upsert(&mut db.providers, args["provider"].clone());
        Value::Null
    });
    on("delete_provider", |db, args| {
        db.providers.retain(|p| p["id"] != args["id"]);
        db.models.retain(|m| m["providerId"] != args["id"]);
        Value::Null
    });
    on("list_provider_models", |db, _| json!(db.models));
    on("list_provider_models_for", |db, args| {
        json!(db.models.iter().filter(|m| m["providerId"] == args["providerId"]).collect::<Vec<_>>())
    });
    on("upsert_provider_model", |db, args| {
        upsert(&mut db.models, args["model"].clone());
        Value::Null
    });
    on("delete_provider_model", |db, args| {
        db.models.retain(|m| m["providerId"] != args["providerId"] || m["modelKey"] != args["modelKey"]);
        Value::Null
    });
    on("replace_provider_models", |db, args| {
        db.models.retain(|m| m["providerId"] != args["providerId"]);
        db.models.extend(args["models"].as_array().cloned().unwrap_or_default());
        Value::Null
    });
    on("client_prefs_get", |db, _| json!({"seeded": true, "values": db.prefs}));
    on("client_prefs_save", |db, args| {
        for entry in args["entries"].as_array().into_iter().flatten() {
            if let Some(key) = entry[0].as_str() {
                db.prefs.insert(key.to_string(), entry[1].clone());
            }
        }
        Value::Null
    });
    (host, db)
}

/// Drives a future that never waits on anything but the fake host.
pub fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let mut future = std::pin::pin!(future);
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut context) {
            return out;
        }
    }
}
