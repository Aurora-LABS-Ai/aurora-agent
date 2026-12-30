//! The Providers page with made-up accounts, keys and figures. Nothing is read
//! from this PC and nothing is sent anywhere.
//!
//! `cargo run --example providers -- [--outlines] [--light] [--narrow] [--tall] [--away] [--nokey] [--refuse] [--look-only] [--signed-out] [--no-session] [--click X,Y] [--open ID] [--tab NAME]`

use std::sync::Arc;

use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_providers::ProvidersPage;
use aurora_theme as theme;
use gpui_kit::*;
use serde_json::{json, Value};

const DEEPSEEK: &str = "deepseek-4-1-flash-1017";
const KIMI: &str = "kimi-k3-1-pro";

fn account(id: &str, email: &str, balance: f64, on: bool) -> Value {
    json!({
        "id": id, "name": id, "label": id, "email": email, "isMain": id == "studio-main",
        "hasKey": true, "keyHint": "dc_made…0000", "hasCloud": true, "clientIdHint": "MadeUp…01",
        "keyCheck": {"ok": true},
        "cloud": {
            "balance": {"amount": balance, "currency": "usd"},
            "status": {"status": "active", "hasMinimumBalance": true},
            "quotaTier": 1,
            "rateLimits": [{"model": DEEPSEEK, "rpm": 60, "tpm": 3000000}],
            "usage": {"requests": 5881, "inputTokens": 35400000, "cacheReadTokens": 828000000, "outputTokens": 5300000},
            "apiKeys": [
                {"id": "k1", "label": "aurora", "maskedKey": "dc_made…0000", "createdAt": "2026-11-18T08:00:00Z", "usedByAurora": true},
                {"id": "k2", "label": "old laptop", "maskedKey": "dc_made…1111", "createdAt": "2026-10-02T08:00:00Z", "usedByAurora": false}
            ]
        },
        "models": [{"code": DEEPSEEK, "state": if on { "on" } else { "off" }}, {"code": KIMI, "state": "off"}],
        "accountBenches": [], "liveLimits": [{"limitRequests": 60, "remainingRequests": 57}]
    })
}

fn overview() -> Value {
    let mut stopped = account("spare-project", "spare@example.test", -0.09, false);
    stopped["keyCheck"] = json!({"ok": false, "error": "Verda suspended this account's project.", "code": "tenant_suspended"});
    stopped["cloud"]["status"] = json!({"status": "suspended", "hasMinimumBalance": false});
    json!({
        "accounts": [
            account("studio-main", "main@example.test", 83.98, true),
            account("backup-one", "one@example.test", 70.49, true),
            stopped
        ],
        "mainId": "studio-main",
        "routes": [{"model": DEEPSEEK, "accountId": "studio-main"}, {"model": KIMI}],
        "totals": [{"currency": "usd", "amount": 154.47, "accounts": 2}],
        "notCounted": ["spare-project is suspended"],
        "catalog": [
            {"code": DEEPSEEK, "name": "DeepSeek V4.1 Flash 1017", "inputPerMtok": 0.15, "outputPerMtok": 0.6},
            {"code": KIMI, "name": "Kimi K3.1 Pro", "inputPerMtok": 2, "outputPerMtok": 10}
        ],
        "tiers": [{"tier": 2, "rateLimits": [{"model": DEEPSEEK, "rpm": 300, "tpm": 10000000}]}],
        "readAtMs": chrono::Utc::now().timestamp_millis() - 40_000
    })
}

/// A made-up row with everything a row can show.
fn rich(key: &str, order: i32) -> Value {
    let mut row = sample::model("deepseek", key, order);
    row["label"] = json!("DeepSeek V4 Flash");
    row["supportsVision"] = json!(true);
    row["priceCacheMissPerMtok"] = json!(0.15);
    row["priceOutputPerMtok"] = json!(0.6);
    row["reasoning"] =
        json!({"type": "effort", "levels": ["low", "medium", "high"], "default": "high"});
    row
}

fn catalog() -> Value {
    json!({"deepseek": {"id": "deepseek", "name": "DeepSeek", "models": {"m": {"id": "deepseek-v4-pro", "name": "DeepSeek V4 Pro", "tool_call": true, "reasoning": true, "limit": {"context": 1048576, "output": 65536}, "cost": {"input": 0.6, "output": 2.4, "cache_read": 0.06}}}}})
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let light = args.iter().any(|a| a == "--light");
    let away = args.iter().any(|a| a == "--away");
    let width = if args.iter().any(|a| a == "--narrow") {
        theme::WINDOW_MIN_WIDTH
    } else {
        theme::WINDOW_WIDTH
    };
    let height = if args.iter().any(|a| a == "--tall") {
        theme::WINDOW_HEIGHT * 1.7
    } else {
        theme::WINDOW_HEIGHT
    };
    let tab = args
        .iter()
        .position(|a| a == "--tab")
        .and_then(|at| args.get(at + 1))
        .cloned();
    let open = args
        .iter()
        .position(|a| a == "--open")
        .and_then(|at| args.get(at + 1))
        .cloned();
    // `--click X,Y` (client pixels, repeatable): a press inside the window only.
    let clicks: Vec<(f32, f32)> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == "--click")
        .filter_map(|(at, _)| args.get(at + 1)?.split_once(','))
        .filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
        .collect();

    let chat = args.iter().any(|a| a == "--chat");
    // The two other states of an account card: nothing to ask with, and a refusal.
    let key = if args.iter().any(|a| a == "--nokey") {
        ""
    } else {
        "made-up-key"
    };
    let refuse = args.iter().any(|a| a == "--refuse");
    let mut anthropic = sample::provider("anthropic", "Anthropic", "made-up-key", false);
    anthropic["providerType"] = json!("anthropic-api");
    let mut deepseek = sample::provider("deepseek", "DeepSeek", "made-up-key", false);
    deepseek["apiKeys"] = json!(["made-up-backup-one", "made-up-backup-two"]);
    let kenari = sample::provider("kenari", "kenari", key, false);
    let mut minimax = sample::provider("minimax", "MiniMax", key, false);
    minimax["providerType"] = json!("minimax");
    let (host, db) = sample::host(Db {
        providers: vec![
            anthropic,
            deepseek,
            kenari,
            minimax,
            sample::provider("local", "A model on this PC", "made-up-key", true),
            sample::provider("ark", "Volcano Ark", "made-up-key", false),
            {
                let mut row = sample::provider("antigravity", "Antigravity", "", false);
                row["providerType"] = json!("antigravity");
                row["requiresApiKey"] = json!(false);
                row
            },
            sample::provider("gateway", "My gateway", "", true),
            sample::provider("opencode-go", "OpenCode Go", "made-up-key", false),
            {
                let mut row = sample::provider("modal", "Modal", "wk-made.ws-up", false);
                row["baseUrl"] = json!("https://inference.us-west.modal.direct/v1");
                row
            },
        ],
        models: vec![
            rich("deepseek-v4-flash", 0),
            sample::model("deepseek", "deepseek-v4-pro", 1),
            sample::model("local", "qwen3", 0),
            sample::model("opencode-go", "glm-5.3", 0),
            sample::model("opencode-go", "qwen3.8-max", 1),
            sample::model("modal", "maya--ep-kimi-k3-server.us-west.modal.direct", 0),
            sample::model("modal", "maya--ep-glm-5-3-server.us-west.modal.direct", 1),
        ],
        ..Db::default()
    });
    if chat {
        db.lock()
            .unwrap_or_else(|p| p.into_inner())
            .settings
            .insert("auroraSurface".into(), json!("chat"));
    }
    host.answer("verda_overview", overview())
        .answer("deepseek_balance_get", json!({"isAvailable": true, "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 90_000, "balances": [{"currency": "USD", "total": 18.42, "granted": 0, "toppedUp": 18.42}]}))
        .answer("kenari_usage", json!({"plan_name": "Studio", "window_5h": {"used_frac": 0.34, "resets_in_secs": 8100}, "window_week": {"used_frac": 0.78, "remaining_rp": 55000, "budget_rp": 250000, "resets_in_secs": 190000}, "window_month": {"used_frac": 0.93, "remaining_rp": 70000, "budget_rp": 1000000}, "coupon": {"name": "Welcome", "remaining_rp": 25000}, "alert_pct": 80, "near_limit": true}))
        .answer("minimax_usage_get", json!({"quotas": [{"modelName": "general", "intervalRemainingPercent": 62, "intervalResetsInMs": 7_200_000, "weeklyRemainingPercent": 91, "weeklyResetsInMs": 300_000_000}]}))
        .answer("models_dev_catalog", catalog())
        .answer("provider_list_models", json!([{"id": "deepseek-v4-flash"}, {"id": "deepseek-v4-pro"}, {"id": "deepseek-v5-preview", "displayName": "DeepSeek V5 Preview"}]))
        .answer("anthropic_console_status", json!({"connected": !args.iter().any(|a| a == "--no-session"), "orgName": "Made-up org", "savedAt": "2026-12-01T10:00:00Z", "keyHint": "…AgAA"}))
        .answer("anthropic_console_account", json!({"state": if args.iter().any(|a| a == "--no-session") { "notConnected" } else { "ready" }, "account": {"orgName": "Made-up org", "currency": "USD", "balanceCents": 7810, "purchasedCents": 0, "grants": [{"name": "API credit (Max)", "remainingCents": 7810, "grantedCents": 10000, "expiresAt": "2026-12-25T08:43:24Z"}], "spendCapCents": 50000, "monthSpendCents": 0, "monthResetsAt": "2027-01-01T00:00:00Z", "autoReload": {"enabled": false, "thresholdCents": 500, "targetCents": 2000}, "cacheStatus": "ok", "cacheWarning": false, "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 120_000}}))
        .answer("verda_account_enable_model", Value::Null)
        .answer("verda_account_disable_model", Value::Null)
        .answer("claude_code_auth_status", json!({"signedIn": !args.iter().any(|a| a == "--signed-out"), "canInfer": true, "email": "dev@example.test", "signInAgainInDays": 2}))
        .answer("claude_code_usage_get", json!({"plan": "max_5x", "fiveHour": {"usedPercent": 34, "resetsInSeconds": 8100}, "sevenDay": {"usedPercent": 78, "resetsInSeconds": 190000}, "sevenDayOpus": {"usedPercent": 93, "resetsInSeconds": 190000}, "extraUsage": {"enabled": true, "usedCredits": 12, "monthlyLimit": 100}, "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 100_000}))
        .answer("claude_code_accounts_list", json!([{"id": "1", "source": "signIn", "isMain": true, "status": {"email": "dev@example.test", "plan": "max_5x", "canInfer": true}, "usage": {"fiveHour": {"usedPercent": 34}}}, {"id": "2", "source": "claudeCodeImport", "isMain": false, "status": {"email": "second@example.test", "plan": "pro", "canInfer": false}}]))
        .answer("codex_auth_status", json!({"signedIn": true, "email": "dev@example.test", "accountId": "a"}))
        .answer("codex_resets_list", json!({"credits": [{"id": "r1", "title": "Full reset", "supportedByPlan": true}]}))
        .answer("claude_code_auth_begin", json!("https://claude.ai/oauth/authorize?code=true&state=made-up"))
        .answer("antigravity_models_list", json!({"models": [{"id": "gemini-4-pro", "label": "Gemini 4 Pro", "noticeTitle": "Leaving", "notice": "Gemini 3 ends on 1 January."}]}))
        .answer("codex_usage_get", json!({"planType": "pro", "limitReached": true, "resetCredits": {"available": 2}, "primary": {"usedPercent": 100, "windowMinutes": 300, "resetsInSeconds": 4000}, "secondary": {"usedPercent": 40, "windowMinutes": 10080, "resetsInSeconds": 300000}, "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 50_000}))
        .answer("codex_accounts_list", json!({"accounts": [{"accountId": "a", "email": "dev@example.test", "planType": "pro", "isMain": true, "isActive": true, "spent": true, "usage": {"credits": {"hasCredits": true, "balance": "1200"}}}, {"accountId": "b", "email": "team@example.test", "planType": "team", "isMain": false, "usage": {"credits": {"hasCredits": true, "balance": "40"}, "resetCredits": {"available": 1}}}]}))
        .answer("modal_cli_status", json!({"installed": true, "version": "1.5.5", "profiles": [{"name": "maya", "workspace": "maya", "active": true}, {"name": "ali", "workspace": "ali"}]}))
        .answer("modal_workspaces", json!({"active": "maya", "saved": [{"workspace": "maya", "region": "us-west", "endpointCount": 2}]}))
        .answer("modal_cli_billing_summary", json!({"billedCost": 4.2, "llmTokensCost": 3.1, "endpointCost": 1.1, "creditsApplied": 30.0}))
        .answer("opencode_usage", json!({"usage": {"rolling": {"percent": 22, "resetsAt": "2030-01-01T00:00:00Z"}, "weekly": {"percent": 74}, "monthly": {"percent": 93}}}))
        .answer("commandcode_auth_status", json!({"signedIn": true}))
        .answer("commandcode_usage_get", json!({"planLabel": "Pro", "accountEmail": "dev@example.test", "renewsAt": "2027-01-02T00:00:00Z", "credits": {"monthly": 12.5, "purchased": 0, "free": 0}, "fiveHour": {"used": 3, "cap": 10}, "weekly": {"used": 40, "cap": 40, "exceeded": true}}))
        .answer("video_model_catalog", json!({"defaultModel": "made-up-video", "models": [{"model": "made-up-video", "label": "Made-up Video", "vendor": "MiniMax", "api": "video", "access": "Plan", "input": "Text or a first frame", "duration": [6, 10], "resolutions": ["768P", "1080P"], "note": "Sample"}]}))
        .answer("cursor_auth_status", json!({"signedIn": !args.iter().any(|a| a == "--signed-out"), "cursorAppDetected": true, "email": "dev@example.test"}))
        .answer("cursor_usage_get", json!({"windows": [{"label": "Included usage", "usedPercent": 42, "usedUsd": 8.4, "limitUsd": 20}], "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 30_000}))
        .answer("cursor_models_list", json!({"models": [{"model": {"modelId": "composer-2.5", "displayName": "Composer 2.5", "enabled": true, "supportsThinking": false}, "isLegacy": false, "baseModelId": "cursor-default"}, {"model": {"modelId": "gpt-5.6-sol", "displayName": "GPT-5.6 Sol", "enabled": false, "supportsThinking": true}, "isLegacy": false}, {"model": {"modelId": "old-model", "displayName": "Old Model", "enabled": false}, "isLegacy": true}], "enabledCount": 1}))
        .answer("antigravity_auth_status", json!({"signedIn": true, "email": "dev@example.test"}))
        .answer("antigravity_quota_get", json!({"plan": "Starter Quota", "groups": [{"name": "Gemini", "buckets": [{"label": "This week", "remainingPercent": 61}, {"label": "5 hours", "remainingPercent": 100}]}, {"name": "Claude and GPT models", "buckets": [{"label": "Weekly", "remainingPercent": 84}, {"label": "5-hour", "remainingPercent": 69}]}], "credits": [{"amount": 0, "minimumToUse": 50}], "fetchedAtMs": chrono::Utc::now().timestamp_millis() - 40_000}))
        .answer("antigravity_accounts_list", json!([{"id": "1", "isMain": true, "status": {"email": "dev@example.test", "tierName": "Free"}, "quota": {"groups": [{"name": "Gemini", "buckets": [{"window": "weekly", "remainingPercent": 61}, {"window": "5h", "remainingPercent": 100}]}]}}]))
        .answer("ark_session_status", json!({"connected": !args.iter().any(|a| a == "--signed-out"), "account_id": "2100001234"}))
        .answer("ark_usage", json!({"tier": "pro", "status": "Running", "has_reward": true, "expires_at": "2027-01-11T15:59:59Z", "window_session": {"used_percent": 0.04, "resets_at_unix": chrono::Utc::now().timestamp() + 14_000}, "window_week": {"used_percent": 74.0, "resets_at_unix": chrono::Utc::now().timestamp() + 300_000}, "window_month": {"used_percent": 93.0}}))
        .answer("provider_test_pick", json!({"ok": true, "wireShape": "chat", "url": "https://made.up/v1/chat/completions", "snippet": "Hello. I am ready.", "latencyMs": 612, "inputTokens": 12, "outputTokens": 6, "reasoningRequested": true, "reasoningReceived": true}))
        .answer("verda_account_retry", Value::Null)
        .answer("verda_cli_profiles", json!([{"profile": "default", "clientIdHint": "MadeUp…01", "added": false}]));
    if args.iter().any(|a| a == "--fail-usage") {
        host.fail(
            "claude_code_usage_get",
            "claude.ai answered 503: credential validation failed.",
        );
    }
    if refuse {
        host.fail(
            "kenari_usage",
            "kenari refused this key: a shared key cannot read the account.",
        );
    }
    let models = Models::new(Arc::clone(&host) as Arc<dyn aurora_host::Host>);

    // As the app does it; also lets the window be captured.
    std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");

    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let mode = if light { theme::Mode::Light } else { theme::Mode::Dark };
        let outlines = std::env::args().any(|a| a == "--outlines");
        theme::apply(cx, &theme::Settings { mode, outlines, ..theme::Settings::default() });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            // `--away` puts it off the screen, where no pointer can reach it.
            window_bounds: Some(if away {
                WindowBounds::Windowed(Bounds::new(point(theme::WINDOW_WIDTH * -4.0, px(0.0)), size(width, height)))
            } else {
                WindowBounds::centered(None, size(width, height), cx)
            }),
            titlebar: Some(TitlebarOptions { title: Some("Aurora providers".into()), ..Default::default() }),
            // Never takes the keyboard from what the person is doing.
            focus: false,
            ..Default::default()
        };
        let clicks = clicks.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            press(clicks, window, cx);
            cx.new(|cx| {
                let mut page = ProvidersPage::new(models.clone(), window, cx);
                if std::env::args().any(|a| a == "--look-only") {
                    page.set_look_only(
                        "This page only shows what is saved for now; changes are switched off in this window.",
                        cx,
                    );
                }
                if let Some(id) = &open {
                    page.open(id, window, cx);
                }
                if let Some(tab) = &tab {
                    page.show_tab(tab, cx);
                }
                page
            })
        })
        .detach_and_log_err(cx);
    });
}

fn press(clicks: Vec<(f32, f32)>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            for (x, y) in clicks {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700)) // theme-exempt: pause between scripted clicks in the example
                    .await;
                let _ = cx.update(|window, cx| {
                    let scale = window.scale_factor();
                    let position = point(px(x / scale), px(y / scale));
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            }
        })
        .detach();
}
