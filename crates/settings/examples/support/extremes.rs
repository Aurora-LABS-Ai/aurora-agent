//! The made-up engine's answers at their two ends, for pictures: far more and
//! far longer than any real data, and nothing at all.

use aurora_host::FakeHost;
use serde_json::{json, Value};

const LONG: &str = "a-very-long-name-that-nobody-would-type-but-somebody-will-have-anyway-2026";

/// Answers every page gets in both cases, as in the plain run.
pub fn plain(host: &FakeHost) {
    host.answer(
        "claude_link_status",
        json!({ "claudeFound": true, "claudeVersion": "2.1.333", "pluginInstalled": true,
                "pluginEnabled": true, "pluginVersion": "0.2.0", "bundledVersion": "0.2.1",
                "updateAvailable": true, "devCopies": 0 }),
    );
    host.answer(
        "read_aloud_validate",
        json!({ "ready": true, "message": "", "voices": ["heart", "bella", "george", "my-own-voice"] }),
    );
    for command in ["speech_stream_validate", "speech_validate_config"] {
        host.answer(command, json!({ "ready": false, "message": "The Phonon-2 model file was not found." }));
    }
}

pub fn overfull(host: &FakeHost) {
    let many = |count: usize, make: &dyn Fn(usize) -> Value| -> Vec<Value> { (0..count).map(make).collect() };
    let sets = many(8, &|n| json!({ "id": format!("s{n}"), "name": format!("{n} {LONG}"), "text": LONG.repeat(20) }));
    host.answer(
        "get_app_settings",
        json!({ "globalInstructionProfiles": sets, "activeGlobalInstructionProfileId": "s0",
                "speechEnabled": true, "speechMode": "live", "speechRuntimePath": format!("D:\\{}", LONG.repeat(3)),
                "mcpBridgeEnabled": true, "titleMakerMode": "cloud",
                "titleMakerBaseUrl": format!("https://{LONG}.example.test/v1"), "titleMakerModel": LONG,
                "subagentsEnabled": true, "phoneTools": true, "browserTools": true }),
    );
    let shells = many(20, &|n| {
        json!({ "id": format!("sh{n}"), "kind": "bash", "label": format!("{LONG} {n}"),
                "path": format!("C:\\{}\\bin\\bash.exe", LONG.repeat(3)), "enabled": n % 2 == 0,
                "preferred": n == 1, "source": "manual", "version": "5.2.999-very-long-version-string",
                "health": { "state": if n % 5 == 0 { "failed" } else { "ready" }, "detail": LONG.repeat(4) } })
    });
    host.answer("shell_profiles_get", json!({ "version": 1, "profiles": shells }));
    let entries = many(60, &|n| {
        json!({ "at": "2026-12-23T08:00:00Z", "level": if n % 3 == 0 { "ERROR" } else { "WARN" },
                "component": format!("{LONG}.{n}"), "message": LONG.repeat(6) })
    });
    host.answer(
        "logs_recent",
        json!({ "path": format!("C:\\Users\\{LONG}\\AppData\\Local\\AuroraIDE\\logs\\aurora.log"),
                "bytes": 5_200_000, "truncated": true, "has_backup": true, "entries": entries }),
    );
    host.answer(
        "aurora_issues_read",
        json!({ "path": "C:\\made-up\\aurora-issues.md", "exists": true,
                "content": (0..30).map(|n| format!("## 2026-12-22 19:02:11Z · thread `{n}`\n\n{}\n\n", LONG.repeat(5))).collect::<String>() }),
    );
    let clients = many(12, &|n| {
        json!({ "pid": 4000 + n, "clientName": LONG, "clientVersion": "2.1.333-beta.12", "connectedAtMs": 0 })
    });
    host.answer("aurora_mcp_clients", json!(clients));
    host.answer(
        "aurora_mcp_client_config",
        json!({ "snippet": format!("{{\n  \"command\": \"C:\\\\{}\\\\aurora.exe\"\n}}", LONG.repeat(3)) }),
    );
    let folders = many(80, &|n| json!({ "path": format!("{LONG}/{LONG}-{n}"), "files": 9000 + n }));
    host.answer("code_index_list_folders", json!({ "totalFiles": 48_211, "folders": folders }));
    let stored = many(30, &|n| {
        json!({ "projectId": format!("p{n}"), "workspace": format!("C:\\{LONG}\\{LONG}\\project-{n}"),
                "bytes": 940_437_184_u64, "updatedAt": 1_790_000_000_000_i64, "building": false,
                "workspaceExists": n % 3 != 0 })
    });
    host.answer("code_index_list_storage", json!(stored));
    let today = chrono::Local::now().date_naive();
    let days = many(40, &|n| {
        json!({ "date": (today - chrono::Duration::days(39 - n as i64)).to_string(),
                "inputTokens": 900_000_000_u64 + n as u64, "outputTokens": 120_000_000_u64,
                "cacheReadTokens": 9_000_000_000_u64, "turns": 999 })
    });
    let models = many(30, &|n| {
        json!({ "model": format!("{LONG}-{n}"), "providers": [LONG], "requests": 1_234_567,
                "tokens": 98_765_432_100_u64, "inputTokens": 88_000_000_000_u64,
                "outputTokens": 10_000_000_000_u64, "cacheReadTokens": 71_000_000_000_u64,
                "costUsd": 1_234_567.0, "pricedRequests": 12 })
    });
    let projects = many(30, &|n| {
        json!({ "root": format!("C:\\{LONG}\\{LONG}-{n}"), "surface": "build", "requests": 99_999, "tokens": 19_000_000_000_u64 })
    });
    let tools = many(30, &|n| json!({ "name": format!("mcp_{LONG}_{n}"), "count": 1_000_000 - n }));
    host.answer(
        "usage_stats_get",
        json!({ "userName": format!("{LONG} {LONG}"), "totalThreads": 987_654, "totalRequests": 12_345_678,
                "lifetimeInputTokens": 918_400_000_000_u64, "lifetimeOutputTokens": 92_100_000_000_u64,
                "lifetimeCacheReadTokens": 9_996_000_000_000_u64, "days": days,
                "hourOfWeek": vec![vec![999_u64; 24]; 7],
                "cost": { "usd": 12_590_000.0, "pricedRequests": 1620 },
                "models": models, "projects": projects, "topTools": tools }),
    );
    let strips = many(6, &|n| {
        json!({ "id": format!("strip-{n}"), "name": format!("{LONG} {n}"), "address": "AA:BB:CC:00:00:01" })
    });
    let states = many(6, &|n| json!({ "id": format!("strip-{n}"), "state": "unreachable", "detail": LONG.repeat(3) }));
    let moment = |kind: &str| {
        json!({ "kind": kind, "enabled": true, "target": { "kind": "all" }, "colour": "#2f90eb", "effect": "breathe" }) // theme-exempt: strip data
    };
    host.answer(
        "lights_get",
        json!({ "settings": { "featureEnabled": true, "enabled": true, "strips": strips,
                    "quietHours": { "enabled": true, "start": "23:00", "end": "07:30" },
                    "moments": [moment("needsYou"), moment("error"), moment("commandFinished"),
                                moment("done"), moment("recording"), moment("working")],
                    "live": { "streamBreathe": true, "streamStrips": { "kind": "all" },
                              "background": true, "backgroundStrips": { "kind": "all" },
                              "contextGauge": true, "contextStrips": { "kind": "all" } } },
                "status": { "available": false, "problem": LONG.repeat(4), "strips": states } }),
    );
    host.answer(
        "read_aloud_validate",
        json!({ "ready": true, "message": "", "voices": (0..60).map(|n| format!("{LONG}-{n}")).collect::<Vec<_>>() }),
    );
}

pub fn empty(host: &FakeHost) {
    for (command, answer) in [
        ("get_app_settings", json!({})),
        ("client_prefs_get", json!({ "seeded": true, "values": {} })),
        ("get_all_tool_settings", json!([])),
        ("get_all_providers", json!([])),
        ("list_provider_models", json!([])),
        ("shell_profiles_get", json!({ "version": 1, "profiles": [] })),
        ("logs_recent", json!({ "path": "C:\\made-up\\aurora.log", "bytes": 0, "entries": [] })),
        ("aurora_issues_read", json!({ "path": "C:\\made-up\\aurora-issues.md", "exists": false, "content": "" })),
        ("aurora_mcp_clients", json!([])),
        ("code_index_list_storage", json!([])),
        ("code_index_list_folders", json!({ "totalFiles": 0, "folders": [] })),
        ("code_index_build_status", json!({ "index": { "built": false }, "settings": {}, "job": null })),
        ("usage_stats_get", json!({ "userName": "" })),
        ("claude_link_status", json!({ "claudeFound": false })),
        ("lights_get", json!({ "settings": { "featureEnabled": true, "enabled": false, "strips": [], "moments": [] },
                               "status": { "available": true, "strips": [] } })),
    ] {
        host.answer(command, answer);
    }
}
