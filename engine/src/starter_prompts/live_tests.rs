//! A live check against a real provider and a real project. Ignored by
//! default; everything it needs comes from the environment, and what it writes
//! (the run log and the saved rows) goes to a temporary folder, never into the
//! project's own Aurora data:
//!
//! ```text
//! STARTER_LIVE_TYPE=cursor STARTER_LIVE_MODEL=composer-2.5-fast \
//! STARTER_LIVE_WORKSPACE=C:/…/admin-portalhub \
//! STARTER_LIVE_PROJECT_DIR=%LOCALAPPDATA%/AuroraIDE/projects/<slug> \
//! cargo test --lib starter_prompts::live_tests -- --ignored --nocapture
//! ```
//! `STARTER_LIVE_KEY` / `STARTER_LIVE_BASE_URL` for providers that need them.

use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::agent_runtime::session_store::SessionStore;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} must be set for this live test"))
}

#[tokio::test]
#[ignore = "needs a configured provider and a real project"]
async fn a_real_project_gets_four_rows_through_the_tool_and_is_logged() {
    let model = env("STARTER_LIVE_MODEL");
    let kind = env("STARTER_LIVE_TYPE");
    let config: ProviderConfigSnapshot = serde_json::from_value(json!({
        "providerId": kind,
        "providerType": kind,
        "baseUrl": std::env::var("STARTER_LIVE_BASE_URL").unwrap_or_default(),
        "apiKey": std::env::var("STARTER_LIVE_KEY").unwrap_or_default(),
        "model": model,
    }))
    .expect("a provider config");
    let workspace = PathBuf::from(env("STARTER_LIVE_WORKSPACE"));
    let project_dir = PathBuf::from(env("STARTER_LIVE_PROJECT_DIR"));
    let store = SessionStore::new_project(project_dir.clone());

    let fingerprint = store::fingerprint(&workspace, &project_dir, &store);
    let facts = brief::gather(&workspace, &project_dir, &store);
    let result = run(&config, &model, "live-run", &facts).await;

    let out = std::env::temp_dir().join(format!("aurora-starter-live-{}", uuid::Uuid::new_v4()));
    log::write_run(&out, &result.record);
    if !result.rows.is_empty() {
        store::write(&out, &store::new_cache(fingerprint, &model, "live-run", result.rows.clone())).unwrap();
    }

    println!("shape:   {} ({} chats, {} tree entries)", facts.shape(), facts.chats.len(), facts.tree.len());
    println!("input:   {} chars", result.record.input_chars);
    println!("time:    {} ms, via {}", result.record.latency_ms, result.record.answered_via);
    println!("usage:   {:?}", result.record.usage);
    println!("error:   {:?}", result.record.error);
    for row in &result.rows {
        println!("- [{}] {}{}\n    why: {}", row.kind, row.title, row.chat_id.as_deref().map(|c| format!(" (opens chat {c})")).unwrap_or_default(), row.why);
    }
    println!("written: {}", out.display());
    assert_eq!(result.rows.len(), ROW_COUNT, "four rows");
}
