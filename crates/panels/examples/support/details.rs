//! Made-up figures for the two detail tabs.
use aurora_host::FakeHost;
use serde_json::{json, Value};

pub fn register(host: &FakeHost, state: &str) {
    let turns: Vec<Value> = (1..=14u64).map(|i| {
        let long = [4, 9, 61, 12, 30, 180, 22, 8, 45, 95, 14, 6, 70, 33][(i - 1) as usize];
        json!({"index": i, "durationMs": long * 1000, "prompt": "Check the release notes against the file list",
            "toolCalls": 3 + i % 4, "failedCalls": u64::from(i == 6 || i == 11), "contextTokens": 9000 * i,
            "outputTokens": 800 * i, "requests": 2 + i % 3, "cacheReadTokens": 8000 * i, "model": "Local demo",
            "compacted": i == 10})
    }).collect();
    host.answer("conversation_stats_get", json!({"title": "Release notes", "workspaceRoot": "D:\\demo\\orbit",
        "createdAt": 1_790_000_000_000u64, "updatedAt": 1_790_003_600_000u64, "messages": 86, "turns": 14,
        "activeMs": 589000, "spanMs": 3600000, "longestTurnMs": 180000, "thinkingMs": 64000, "compactions": 1,
        "toolCalls": 63, "toolSucceeded": 57, "toolFailed": 4, "toolUnresolved": 2,
        "tools": [{"name": "file_read", "calls": 30, "failed": 1}, {"name": "grep", "calls": 21, "failed": 0}],
        "inputTokens": 1_240_000, "outputTokens": 84_000, "cacheReadTokens": 1_100_000, "cacheWriteTokens": 90_000,
        "totalTokens": 1_324_000, "requests": 41, "costUsd": 1.84, "costReportedRequests": 41,
        "models": [{"name": "Local demo", "requests": 41, "inputTokens": 1_240_000, "outputTokens": 84_000}],
        "peakContextTokens": 126_000, "contextWindow": 200_000, "turnStats": turns}));
    if state == "session-error" {
        host.fail(
            "conversation_stats_get",
            "Couldn't read that conversation: it was deleted.",
        );
    }
    host.answer(
        "get_all_providers",
        json!([{"id": "demo", "name": "Local demo"}]),
    );
    host.answer("project_stats_get", json!({"totalConversations": 3, "archivedConversations": 1, "totalTurns": 48,
        "totalActiveMs": 9_200_000, "inputTokens": 4_200_000, "outputTokens": 310_000, "cacheReadTokens": 3_900_000,
        "totalRequests": 214, "topModels": [{"name": "demo:sonnet", "threads": 3, "tokens": 3_100_000}, {"name": "demo:haiku", "threads": 1, "tokens": 900_000}],
        "topTools": [{"name": "file_read", "count": 120}, {"name": "grep", "count": 64}, {"name": "shell_execute", "count": 18}],
        "requestsByProvider": [{"providerId": "demo", "requests": 190, "threads": 3, "models": [{"model": "sonnet", "requests": 150}]},
            {"providerId": "9f2c4a11-77", "requests": 24, "threads": 1, "models": []}],
        "longestTurns": [{"threadId": "a", "threadTitle": "Release notes", "prompt": "Rewrite the release notes from the change list and check every file named in them", "durationMs": 640000}],
        "conversations": [{"threadId": "a", "title": "Release notes", "updatedAt": "2026-09-20T10:00:00Z", "turns": 14, "activeMs": 589000, "model": "demo:sonnet"},
            {"threadId": "b", "title": "Keyboard navigation", "updatedAt": "2026-09-18T10:00:00Z", "turns": 20, "activeMs": 4_100_000, "archived": true}]}));
}
