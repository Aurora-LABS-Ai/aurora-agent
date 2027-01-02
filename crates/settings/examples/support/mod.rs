//! The made-up engine of the example: it keeps what is written to it in memory.

pub mod extremes;

use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use serde_json::{json, Map, Value};

fn app() -> Map<String, Value> {
    let value = json!({
        "speechEnabled": true,
        "speechMode": "live",
        "speechRuntimePath": "D:\\tools\\crispasr",
        "titleMakerMode": "cloud",
        "titleMakerBaseUrl": "https://api.example.test/v1",
        "titleMakerModel": "tiny-titles",
        "liveStatusPlace": "composer",
        "compactionThresholdPct": 80,
        "compactionSummaryBudget": 16000,
        "browserTools": true,
        "phoneTools": true,
        "subagentsEnabled": true,
        "mcpBridgeEnabled": true,
        "globalInstructionProfiles": [
            { "id": "a", "name": "Default", "text": "Answer briefly.\nPrefer small, focused changes." },
            { "id": "b", "name": "Reviewer", "text": "Look for bugs first." },
        ],
        "activeGlobalInstructionProfileId": "a",
    });
    value.as_object().cloned().unwrap_or_default()
}

fn prefs() -> Map<String, Value> {
    let mut prefs = Map::new();
    let theme = json!({ "state": { "transcriptWorkCards": true, "commandCenterShortcut": "Mod+K" }, "version": 3 });
    let refine = json!({ "state": { "enabled": true, "llamaDir": "D:\\llama", "modelPath": "" }, "version": 0 });
    let read = json!({ "state": { "enabled": true, "voiceFolder": "D:\\tools\\kokoro" }, "version": 0 });
    prefs.insert("aurora-agent-window-theme".into(), json!(theme.to_string()));
    prefs.insert("aurora-agent-window-refine".into(), json!(refine.to_string()));
    prefs.insert("aurora-agent-window-read-aloud".into(), json!(read.to_string()));
    prefs
}

/// `failing`: every save is refused, to see how that is shown.
pub fn engine(failing: bool) -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    let app = Arc::new(Mutex::new(app()));
    let prefs = Arc::new(Mutex::new(prefs()));

    let saved = app.clone();
    host.answer_with("get_app_settings", move |_| {
        Ok(Value::Object(saved.lock().unwrap().clone()))
    });
    let saved = prefs.clone();
    host.answer_with("client_prefs_get", move |_| {
        Ok(json!({ "seeded": true, "values": *saved.lock().unwrap() }))
    });
    if failing {
        for command in [
            "save_app_settings_entries",
            "client_prefs_save",
            "lights_feature_set",
            "code_index_save_settings",
        ] {
            host.fail(command, "the disk is full");
        }
    } else {
        let saved = app.clone();
        host.answer_with("save_app_settings_entries", move |args| {
            for entry in args["entries"].as_array().into_iter().flatten() {
                saved.lock().unwrap().insert(
                    entry[0].as_str().unwrap_or_default().to_string(),
                    entry[1].clone(),
                );
            }
            Ok(Value::Null)
        });
        let saved = prefs.clone();
        host.answer_with("client_prefs_save", move |args| {
            for entry in args["entries"].as_array().into_iter().flatten() {
                saved.lock().unwrap().insert(
                    entry[0].as_str().unwrap_or_default().to_string(),
                    entry[1].clone(),
                );
            }
            Ok(Value::Null)
        });
        host.answer_with("lights_feature_set", |args| Ok(args["enabled"].clone()));
        host.answer("code_index_save_settings", Value::Null);
    }
    host.answer(
        "get_all_tool_settings",
        json!([{ "toolName": "file_write", "approvalMode": "auto", "updatedAt": "" }]),
    );
    if failing {
        host.fail("set_tool_approval", "the disk is full");
    } else {
        host.answer("set_tool_approval", Value::Null);
    }
    host.answer(
        "shell_profiles_get",
        json!({ "version": 1, "profiles": [
            { "id": "git", "kind": "bash", "label": "Git Bash", "path": "C:\\Program Files\\Git\\bin\\bash.exe",
              "enabled": true, "preferred": false, "source": "scan", "version": "5.2",
              "health": { "state": "ready" } },
            { "id": "pwsh", "kind": "pwsh", "label": "PowerShell 7", "path": "C:\\Program Files\\PowerShell\\7\\pwsh.exe",
              "enabled": true, "preferred": true, "source": "scan", "version": "7.5",
              "health": { "state": "ready" } },
            { "id": "mine", "kind": "bash", "label": "Old bash", "path": "D:\\old\\bash.exe",
              "enabled": true, "preferred": false, "source": "manual",
              "health": { "state": "degraded", "detail": "It starts, but cannot reach ls or sed." } },
        ] }),
    );
    host.answer(
        "logs_recent",
        json!({ "path": "C:\\Users\\you\\AppData\\Local\\AuroraIDE\\logs\\aurora.log", "bytes": 184_320,
                "truncated": true, "has_backup": true, "entries": [
            { "at": "2026-12-23T08:00:00Z", "level": "INFO", "component": "startup", "message": "Aurora started" },
            { "at": "2026-12-23T08:12:05Z", "level": "WARN", "component": "mcp", "message": "server `files` did not answer within 20 s" },
            { "at": "2026-12-23T08:14:41Z", "level": "ERROR", "component": "api.responses", "message": "stream ended early: connection reset by peer" },
        ] }),
    );
    host.answer(
        "aurora_issues_read",
        json!({ "path": "C:\\Users\\you\\AppData\\Local\\AuroraIDE\\reports\\aurora-issues.md", "exists": true,
                "content": "## 2026-12-22 19:02:11Z · thread `4f2a`\n\nfile_edit reported success but the file did not change." }),
    );
    let moment = |kind: &str, colour: &str, effect: &str| {
        json!({ "kind": kind, "enabled": kind != "recording", "target": { "kind": "all" },
                "colour": colour, "effect": effect })
    };
    let view = json!({
        "settings": {
            "featureEnabled": true, "enabled": true,
            "strips": [
                { "id": "strip-1", "name": "Middle", "address": "AA:BB:CC:00:00:01" },
                { "id": "strip-2", "name": "Side Panel", "address": "AA:BB:CC:00:00:02" },
            ],
            "quietHours": { "enabled": true, "start": "23:00", "end": "07:30" },
            "moments": [
                moment("needsYou", "#ffb020", "breathe"), moment("error", "#ff5a52", "flash"), // theme-exempt: strip data
                moment("commandFinished", "#39d98a", "flash"), moment("done", "#39d98a", "solid"), // theme-exempt: strip data
                moment("recording", "#ff5a52", "solid"), moment("working", "#2f90eb", "breathe"), // theme-exempt: strip data
            ],
            "live": { "streamBreathe": false, "streamStrips": { "kind": "all" },
                      "background": true, "backgroundStrips": { "kind": "strips", "ids": ["strip-2"] },
                      "contextGauge": false, "contextStrips": { "kind": "all" } },
        },
        "status": { "available": true, "problem": null, "strips": [
            { "id": "strip-1", "state": "connected",
              "showing": { "label": "Working", "colour": "#2f90eb", "effect": "breathe" } }, // theme-exempt: strip data
            { "id": "strip-2", "state": "unreachable", "detail": "the phone app may be holding it" },
        ] },
    });
    let answer = view.clone();
    host.answer_with("lights_get", move |_| Ok(answer.clone()));
    if failing {
        host.fail("lights_save_settings", "the disk is full");
    } else {
        host.answer_with("lights_save_settings", move |args| {
            Ok(json!({ "settings": args["settings"], "status": view["status"] }))
        });
    }
    let today = chrono::Local::now().date_naive();
    let days: Vec<Value> = (0..40)
        .filter(|n| n % 6 != 3)
        .rev()
        .map(|n| {
            json!({ "date": (today - chrono::Duration::days(n)).to_string(),
                    "inputTokens": 200_000 + (n * 37 % 11) * 90_000, "outputTokens": 30_000 + (n % 5) * 9_000,
                    "cacheReadTokens": 1_500_000, "turns": 12 + (n * 13 % 29) })
        })
        .collect();
    let grid: Vec<Vec<u64>> = (0..7u64)
        .map(|d| {
            (0..24u64)
                .map(|h| if (9..23).contains(&h) { (d * 3 + h) % 9 } else { 0 })
                .collect()
        })
        .collect();
    host.answer(
        "usage_stats_get",
        json!({ "userName": "Sam", "totalThreads": 214, "totalRequests": 3120,
                "lifetimeInputTokens": 18_400_000_u64, "lifetimeOutputTokens": 2_100_000_u64,
                "lifetimeCacheReadTokens": 96_000_000_u64, "days": days, "hourOfWeek": grid,
                "cost": { "usd": 1259.0, "pricedRequests": 1620 },
                "unattributed": { "requests": 80, "tokens": 640_000 },
                "models": [
                    { "model": "swift-1", "providers": ["acme"], "requests": 2100, "tokens": 14_000_000_u64,
                      "inputTokens": 12_000_000_u64, "outputTokens": 2_000_000_u64,
                      "cacheReadTokens": 71_000_000_u64, "costUsd": 902.0, "pricedRequests": 1620 },
                    { "model": "large-pro-2", "providers": ["gone"], "requests": 940, "tokens": 5_900_000_u64,
                      "inputTokens": 5_000_000_u64, "outputTokens": 900_000_u64,
                      "cacheReadTokens": 25_000_000_u64 },
                    { "model": "quick-mini-4", "providers": ["acme"], "requests": 610, "tokens": 2_400_000_u64,
                      "inputTokens": 2_100_000_u64, "outputTokens": 300_000_u64,
                      "cacheReadTokens": 9_800_000_u64 },
                    { "model": "north-3-flash", "providers": ["acme"], "requests": 320, "tokens": 1_150_000_u64,
                      "inputTokens": 1_000_000_u64, "outputTokens": 150_000_u64,
                      "cacheReadTokens": 2_200_000_u64 },
                    { "model": "deep-coder-v2", "providers": ["acme"], "requests": 140, "tokens": 620_000_u64,
                      "inputTokens": 540_000_u64, "outputTokens": 80_000_u64,
                      "cacheReadTokens": 400_000_u64 },
                    { "model": "tiny-local", "providers": ["acme"], "requests": 55, "tokens": 90_000_u64,
                      "inputTokens": 70_000_u64, "outputTokens": 20_000_u64 },
                    { "model": "old-tryout-1", "providers": ["gone"], "requests": 9, "tokens": 12_000_u64,
                      "inputTokens": 10_000_u64, "outputTokens": 2_000_u64 },
                ],
                "requestsByProvider": [
                    { "providerId": "acme", "requests": 2100, "inputTokens": 12_000_000_u64, "outputTokens": 2_000_000_u64,
                      "cacheReadTokens": 71_000_000_u64, "threads": 180,
                      "models": [{ "model": "swift-1", "requests": 2100, "inputTokens": 12_000_000_u64,
                                   "outputTokens": 2_000_000_u64, "cacheReadTokens": 71_000_000_u64 }] },
                    { "providerId": "gone", "requests": 940, "inputTokens": 5_900_000_u64, "outputTokens": 0 },
                ],
                "projects": [
                    { "root": "C:\\work\\piano-roll", "surface": "build", "requests": 1900, "tokens": 12_400_000_u64,
                      "cacheReadTokens": 61_000_000_u64, "threads": 120 },
                    { "root": "C:\\work\\shop-site", "surface": "build", "requests": 800, "tokens": 5_100_000_u64,
                      "cacheReadTokens": 24_000_000_u64, "threads": 61 },
                    { "surface": "chat", "requests": 300, "tokens": 2_000_000_u64,
                      "cacheReadTokens": 9_000_000_u64, "threads": 28 },
                    { "root": "D:\\notes", "surface": "build", "requests": 120, "tokens": 1_000_000_u64,
                      "cacheReadTokens": 2_000_000_u64, "threads": 5 },
                ],
                "topTools": [
                    { "name": "file_read", "count": 4100 }, { "name": "shell_execute", "count": 1800 },
                    { "name": "file_edit", "count": 1320 }, { "name": "search", "count": 980 },
                    { "name": "file_write", "count": 410 }, { "name": "browser_open", "count": 160 },
                    { "name": "todo_write", "count": 95 }, { "name": "web_fetch", "count": 40 },
                ] }),
    );
    host.answer("lights_feature_get", json!(true));
    host.answer(
        "get_all_providers",
        json!([{ "id": "acme", "name": "Acme", "baseUrl": "https://api.example.test/v1",
                  "apiKey": "made-up", "enabled": true, "requiresApiKey": true }]),
    );
    host.answer(
        "list_provider_models",
        json!([{ "id": "acme::swift-1", "providerId": "acme", "modelKey": "swift-1",
                  "label": "Swift 1", "enabled": true }]),
    );
    host.answer(
        "phone_setup_get",
        json!({ "report": { "ready": false, "defaultFolder": "C:\\Android\\Sdk", "phones": [],
                  "missing": [{ "id": "phone", "title": "No virtual phone",
                                "fix": "Make one in Android Studio's Device Manager." }] },
                "config": { "sdkPath": "", "defaultPhone": "" } }),
    );
    host.answer(
        "aurora_mcp_client_config",
        json!({ "snippet": "{\n  \"mcpServers\": {\n    \"aurora\": { \"command\": \"aurora\", \"args\": [\"mcp\"] }\n  }\n}" }),
    );
    host.answer(
        "native_outside_status",
        json!({ "note": "This window takes work sent with “aurora agent”, over MCP and from Claude Code." }),
    );
    let installed = |state: &str, program: &str| {
        json!({ "state": state, "program": program, "folder": r"C:\Users\made-up\AppData\Local\Aurora\bin" })
    };
    host.answer(
        "native_command_status",
        installed("other", r"C:\Users\made-up\AppData\Local\Programs\Aurora IDE with a rather long folder name\aurora.exe"),
    );
    host.answer("native_menu_status", installed("none", ""));
    host.answer(
        "claude_link_status",
        json!({ "claudeFound": true, "claudeVersion": "2.1.333", "pluginInstalled": false,
                "bundledVersion": "0.2.1", "updateAvailable": false, "devCopies": 0 }),
    );
    host.answer(
        "aurora_mcp_clients",
        json!([{ "pid": 4120, "clientName": "claude-code", "clientVersion": "2.1",
                  "connectedAtMs": std::time::SystemTime::now()
                      .duration_since(std::time::UNIX_EPOCH)
                      .map_or(0, |d| d.as_millis() as u64)
                      .saturating_sub(4 * 60 * 1000) }]),
    );
    host.answer(
        "code_index_build_status",
        json!({
            "index": { "built": true, "files": 492, "symbols": 5210, "refs": 18004, "cacheBytes": 4_404_019,
                       "buildMs": 3200, "reusedFiles": 480, "skippedGenerated": 3, "skippedDirs": ["target"] },
            "settings": { "enabled": true, "autoBuild": true, "searchResults": 8, "searchBytes": 24000,
                          "excludedFolders": ["converter"] },
            "job": null,
        }),
    );
    host.answer(
        "code_index_list_folders",
        json!({ "totalFiles": 492, "folders": [
            { "path": "converter", "files": 381 }, { "path": "converter/formats", "files": 378 },
            { "path": "core", "files": 43 }, { "path": "ui", "files": 61 },
        ] }),
    );
    host.answer(
        "code_index_list_storage",
        json!([
            { "projectId": "p1", "workspace": "C:\\work\\piano-roll", "bytes": 9_437_184, "updatedAt": 1_790_000_000_000_i64,
              "building": false, "workspaceExists": true },
            { "projectId": "p2", "workspace": "C:\\work\\old-site", "bytes": 120_000, "updatedAt": null,
              "building": false, "workspaceExists": false },
        ]),
    );
    host
}
