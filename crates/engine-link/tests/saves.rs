//! What the pages save through the gate, against the real engine on a made-up
//! database: each save changes what it was asked to and every other value in
//! every table, and in `mcp.json`, stays byte for byte. Nothing real is read
//! and nothing can reach the internet.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::{sample, Models};
use aurora_save_gate::{Places, SaveGate, CLOSE_THE_OTHER};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

const READS: &[&str] = &[
    "client_prefs_get",
    "cursor_models_list",
    "get_all_providers",
    "get_all_tool_settings",
    "get_app_settings",
    "get_provider",
    "has_providers",
    "list_provider_models",
    "list_provider_models_for",
    "mcp_get_config_path",
    "provider_catalog_get_presets",
];

/// Every cell of every table as SQL would write it, by `table/first column/column`.
fn cells(database: &Path) -> BTreeMap<String, String> {
    let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("database");
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .expect("tables")
        .query_map([], |row| row.get(0))
        .expect("tables")
        .map(|name| name.expect("name"))
        .collect();
    let mut out = BTreeMap::new();
    for table in tables {
        let columns: Vec<String> = db
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .expect("columns")
            .query_map([], |row| row.get(0))
            .expect("columns")
            .map(|name| name.expect("name"))
            .collect();
        let quoted: Vec<String> = columns.iter().map(|c| format!("quote(\"{c}\")")).collect();
        let mut rows = db.prepare(&format!("SELECT {} FROM \"{table}\"", quoted.join(", "))).expect("rows");
        let mut rows = rows.query([]).expect("rows");
        while let Some(row) = rows.next().expect("row") {
            let key: String = row.get(0).expect("key");
            for (at, column) in columns.iter().enumerate() {
                out.insert(format!("{table}/{key}/{column}"), row.get(at).expect("cell"));
            }
        }
    }
    out
}

/// What differs, as `table/key` (a row added, removed or with a cell changed).
fn changed(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> BTreeSet<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|cell| before.get(*cell) != after.get(*cell))
        .map(|cell| {
            let (row, column) = cell.rsplit_once('/').expect("a cell");
            let (table, key) = row.split_once('/').expect("a row");
            // Stamps move with their row and say nothing more.
            let column = if column == "updated_at" { "" } else { column };
            format!("{table}/{}:{column}", key.trim_matches('\''))
        })
        .collect()
}

#[test]
fn each_save_changes_only_what_it_was_asked_to() {
    let root = std::env::temp_dir().join(format!("aurora-window-saves-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("folder");
    let data = root.join("data");
    std::env::set_var("AURORA_DATA_ROOT", &data);
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");

    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let (link, _events) = EngineLink::start().expect("engine");
    let seed = |command: &str, args: Value| {
        runtime.block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let own = data.to_string_lossy().replace('\\', "/");
    let mcp = seed("mcp_get_config_path", Value::Null).as_str().expect("path").to_string();
    assert!(mcp.replace('\\', "/").starts_with(&own), "{mcp}");

    for (id, order) in [("acme", 0), ("other", 1)] {
        let mut provider = sample::provider(id, id, "not-a-real-key", true);
        provider["baseUrl"] = json!("http://127.0.0.1:9/v1");
        provider["sortOrder"] = json!(order);
        seed("save_provider", json!({ "provider": provider }));
        for (at, key) in ["one", "two"].into_iter().enumerate() {
            seed("upsert_provider_model", json!({ "model": sample::model(id, key, at as i32) }));
        }
    }
    seed("save_app_settings_entries", json!({ "entries": [["selectedModel", "acme:one"], ["agentExecutionMode", "agent"]] }));
    seed("set_tool_approval", json!({ "toolName": "file_read", "approvalMode": "auto" }));
    let blob = r#"{"state":{"transcriptReplyLayout":false,"keptAsItIs":[1,2]},"version":0}"#;
    seed("client_prefs_save", json!({ "entries": [["aurora-agent-window-theme", blob]] }));
    for name in ["kept", "goes"] {
        seed("mcp_add_server", json!({ "config": { "id": name, "name": name, "transport": "stdio",
            "command": "made-up-program", "enabled": false, "autoStart": false } }));
    }

    let running = Arc::new(AtomicBool::new(false));
    let asked = running.clone();
    let places = Places::under(&data);
    let database = places.database.clone();
    let gate = Arc::new(SaveGate::new(Arc::new(link.clone()), READS, places).with_clock(
        move || asked.load(Ordering::SeqCst),
        || chrono::NaiveDate::from_ymd_opt(2026, 12, 23).expect("day"),
    ));
    let host: Arc<dyn Host> = gate.clone();
    let models = Models::new(host.clone());
    runtime.block_on(models.load()).expect("models");
    let save = |command: &str, args: Value| runtime.block_on(host.call(command, args));
    let mut last = cells(&database);
    let mut mcp_last = std::fs::read_to_string(&mcp).expect("mcp.json");
    let mut step = |expected: &[&str]| {
        let now = cells(&database);
        let found = changed(&last, &now);
        let expected: BTreeSet<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(found, expected);
        last = now;
    };

    // Today's Aurora running: nothing moves, not even the copy.
    running.store(true, Ordering::SeqCst);
    let refused = runtime.block_on(models.edit_provider("acme", |p| p.nickname = Some("x".into())));
    assert_eq!(refused, Err(CLOSE_THE_OTHER.to_string()));
    step(&[]);
    assert!(!data.join("backups").exists());
    running.store(false, Ordering::SeqCst);

    runtime.block_on(models.edit_provider("acme", |p| p.nickname = Some("Work".into()))).expect("provider");
    step(&["llm_providers/acme:nickname", "llm_providers/acme:"]);
    runtime.block_on(models.edit_model("acme::one", |m| m.context_window = Some(64_000))).expect("model");
    step(&["provider_models/acme::one:context_window", "provider_models/acme::one:"]);
    runtime.block_on(models.set_selected_model("other:two")).expect("selected");
    // Picking a model also sets whether it thinks, as today's picker does.
    step(&[
        "app_settings/selectedModel:value",
        "app_settings/selectedModel:",
        "app_settings/thinkingEnabled:key",
        "app_settings/thinkingEnabled:value",
        "app_settings/thinkingEnabled:",
    ]);
    save("save_app_settings_entries", json!({ "entries": [["agentExecutionMode", "plan"]] })).expect("setting");
    step(&["app_settings/agentExecutionMode:value", "app_settings/agentExecutionMode:"]);
    save("set_tool_approval", json!({ "toolName": "file_read", "approvalMode": "deny" })).expect("approval");
    step(&["tool_settings/file_read:approval_mode", "tool_settings/file_read:"]);
    let blob = blob.replace("false", "true");
    save("client_prefs_save", json!({ "entries": [["aurora-agent-window-theme", blob]] })).expect("preference");
    step(&[
        "app_settings/clientPref:aurora-agent-window-theme:value",
        "app_settings/clientPref:aurora-agent-window-theme:",
        // The engine stamps its "preferences are here" mark again; the value stays.
        "app_settings/clientPrefsSeeded:",
    ]);
    let kept = seed("get_all_providers", json!({}));
    assert!(kept.to_string().contains("not-a-real-key"), "the keys are where they were");

    assert_eq!(std::fs::read_to_string(&mcp).expect("mcp.json"), mcp_last, "untouched so far");
    save("mcp_remove_server", json!({ "id": "goes" })).expect("remove");
    step(&[]);
    mcp_last = std::fs::read_to_string(&mcp).expect("mcp.json");
    let config: Value = serde_json::from_str(&mcp_last).expect("json");
    assert!(config["mcpServers"]["goes"].is_null());
    assert_eq!(config["mcpServers"]["kept"]["command"], "made-up-program");

    // The day's copy holds what was there before the first save.
    let copy = cells(&data.join("backups").join("settings").join("2026-12-23").join("aurora.db"));
    assert_eq!(copy.get("app_settings/'selectedModel'/value").map(String::as_str), Some(r#"'"acme:one"'"#));

    drop(link);
    let _ = std::fs::remove_dir_all(&root);
}
