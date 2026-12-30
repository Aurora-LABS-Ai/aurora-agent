//! The engine commands this package uses (`host_commands/settings.rs`,
//! `threads.rs`, `sign_ins.rs`).

use std::collections::BTreeMap;

use aurora_host::Host;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

use crate::presets::Preset;
use crate::rows::{self, Rows};
use crate::types::{Model, Provider};

async fn call<T: DeserializeOwned>(host: &dyn Host, command: &str, args: Value) -> Result<T, String> {
    let value = host.call(command, args).await?;
    serde_json::from_value(value).map_err(|e| format!("`{command}` answered in an unexpected shape: {e}"))
}

async fn run(host: &dyn Host, command: &str, args: Value) -> Result<(), String> {
    host.call(command, args).await.map(drop)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

async fn list<T: DeserializeOwned>(host: &dyn Host, command: &str, args: Value) -> Result<Rows<T>, String> {
    let value = host.call(command, args).await?;
    rows::read_list(value).map_err(|e| format!("`{command}` answered in an unexpected shape: {e}"))
}

pub async fn presets(host: &dyn Host) -> Result<Rows<Preset>, String> {
    list(host, "provider_catalog_get_presets", json!({})).await
}

pub async fn app_settings(host: &dyn Host) -> Result<Value, String> {
    call(host, "get_app_settings", json!({})).await
}

/// Writes only these settings.
pub async fn save_settings(host: &dyn Host, entries: Vec<(&str, Value)>) -> Result<(), String> {
    run(host, "save_app_settings_entries", json!({ "entries": entries })).await
}

pub async fn has_providers(host: &dyn Host) -> Result<bool, String> {
    call(host, "has_providers", json!({})).await
}

pub async fn providers(host: &dyn Host) -> Result<Rows<Provider>, String> {
    list(host, "get_all_providers", json!({})).await
}

pub async fn provider(host: &dyn Host, id: &str) -> Result<Option<Provider>, String> {
    match host.call("get_provider", json!({ "id": id })).await? {
        Value::Null => Ok(None),
        row => rows::read_row(row)
            .map(Some)
            .map_err(|bad| format!("The saved provider could not be read, so it was not changed: {}.", bad.why)),
    }
}

pub async fn save_provider(host: &dyn Host, provider: &Provider) -> Result<(), String> {
    let mut row = provider.clone();
    row.updated_at = now();
    if row.created_at.is_empty() {
        row.created_at = row.updated_at.clone();
    }
    run(host, "save_provider", json!({ "provider": row })).await
}

pub async fn delete_provider(host: &dyn Host, id: &str) -> Result<(), String> {
    run(host, "delete_provider", json!({ "id": id })).await
}

pub async fn models(host: &dyn Host) -> Result<Rows<Model>, String> {
    list(host, "list_provider_models", json!({})).await
}

pub async fn models_for(host: &dyn Host, provider_id: &str) -> Result<Rows<Model>, String> {
    list(host, "list_provider_models_for", json!({ "providerId": provider_id })).await
}

fn stamped(model: &Model) -> Model {
    let mut row = model.clone();
    row.updated_at = now();
    if row.created_at.is_empty() {
        row.created_at = row.updated_at.clone();
    }
    row
}

pub async fn upsert_model(host: &dyn Host, model: &Model) -> Result<(), String> {
    run(host, "upsert_provider_model", json!({ "model": stamped(model) })).await
}

pub async fn delete_model(host: &dyn Host, provider_id: &str, model_key: &str) -> Result<(), String> {
    run(host, "delete_provider_model", json!({ "providerId": provider_id, "modelKey": model_key })).await
}

pub async fn replace_models(host: &dyn Host, provider_id: &str, models: &[Model]) -> Result<(), String> {
    let rows: Vec<Model> = models.iter().map(stamped).collect();
    run(host, "replace_provider_models", json!({ "providerId": provider_id, "models": rows })).await
}

#[derive(Deserialize)]
struct Prefs {
    #[serde(default)]
    values: Option<BTreeMap<String, Option<String>>>,
}

pub async fn client_pref(host: &dyn Host, key: &str) -> Result<Option<String>, String> {
    let prefs: Prefs = call(host, "client_prefs_get", json!({})).await?;
    Ok(prefs.values.and_then(|mut values| values.remove(key)).flatten())
}

pub async fn save_client_pref(host: &dyn Host, key: &str, value: &str) -> Result<(), String> {
    run(host, "client_prefs_save", json!({ "entries": [[key, value]] })).await
}

pub async fn set_thread_model(host: &dyn Host, thread_id: &str, model: &str) -> Result<(), String> {
    run(host, "thread_set_model", json!({ "threadId": thread_id, "model": model })).await
}

/// Every id Cursor offers this account: which runs a model row has.
pub async fn cursor_model_ids(host: &dyn Host) -> Result<Vec<String>, String> {
    let catalogue: Value = call(host, "cursor_models_list", json!({})).await?;
    let models = catalogue["models"].as_array();
    Ok(models.into_iter().flatten().filter_map(|m| m["modelId"].as_str().map(str::to_string)).collect())
}
