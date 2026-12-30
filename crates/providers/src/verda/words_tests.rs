//! Ported from `verda-view.test.ts`: the account states read live on
//! 2026-11-28, with made-up names and keys.

use serde_json::{json, Value};

use super::*;
use crate::verda::data::{Account, Overview};

const DEEPSEEK: &str = "deepseek-4-1-flash-1017";
const KIMI: &str = "kimi-k3-1-pro";

fn account(id: &str, over: Value) -> Value {
    let mut base = json!({
        "id": id, "name": id, "label": id, "email": null, "isMain": false, "hasKey": true,
        "keyHint": "dc_made…up00", "hasCloud": true, "clientIdHint": "xx…yy",
        "keyCheck": {"ok": true, "error": null, "code": null},
        "cloud": {
            "balance": {"amount": 70.49, "currency": "usd"},
            "status": {"status": "active", "hasMinimumBalance": true},
            "quotaTier": 1,
            "rateLimits": [{"model": DEEPSEEK, "rpm": 60, "tpm": 3000000}, {"model": KIMI, "rpm": 60, "tpm": 3000000}],
            "usage": {"requests": 5881, "inputTokens": 35400000, "cacheReadTokens": 828000000, "outputTokens": 5300000},
            "apiKeys": []
        },
        "cloudError": null,
        "models": [{"code": DEEPSEEK, "state": "on"}, {"code": KIMI, "state": "off"}],
        "accountBenches": [], "liveLimits": []
    });
    for (key, value) in over.as_object().into_iter().flatten() {
        base[key] = value.clone();
    }
    base
}

fn overview(accounts: Vec<Value>, routes: Value) -> Overview {
    let main = accounts.first().map(|a| a["id"].clone());
    serde_json::from_value(json!({
        "accounts": accounts, "mainId": main, "routes": routes,
        "catalog": [
            {"code": DEEPSEEK, "name": "DeepSeek V4.1 Flash 1017", "inputPerMtok": 0.15, "outputPerMtok": 0.6},
            {"code": KIMI, "name": "Kimi K3.1 Pro", "inputPerMtok": 2, "outputPerMtok": 10}
        ],
        "tiers": [
            {"tier": 1, "rateLimits": [{"model": DEEPSEEK, "rpm": 60, "tpm": 3000000}]},
            {"tier": 2, "rateLimits": [{"model": DEEPSEEK, "rpm": 300, "tpm": 10000000}, {"model": KIMI, "rpm": 300, "tpm": 10000000}]}
        ]
    }))
    .expect("overview")
}

fn suspended() -> Value {
    account(
        "spare",
        json!({
            "keyCheck": {"ok": false, "error": "Verda suspended this account's project.", "code": "tenant_suspended"},
            "cloud": {"balance": {"amount": -0.09, "currency": "usd"}, "status": {"status": "suspended", "hasMinimumBalance": false}}
        }),
    )
}

fn unused() -> Value {
    let mut row = account("pat", json!({}));
    row["cloud"]["usage"] =
        json!({"requests": 0, "inputTokens": 0, "cacheReadTokens": 0, "outputTokens": 0});
    row
}

fn fleet() -> Overview {
    overview(
        vec![
            account("build", json!({"isMain": true})),
            suspended(),
            account("jonas", json!({})),
            unused(),
        ],
        json!([{"model": DEEPSEEK, "accountId": "build", "moved": false}, {"model": KIMI, "accountId": null}]),
    )
}

fn row(o: &Overview, id: &str) -> Account {
    o.accounts
        .iter()
        .find(|a| a.id == id)
        .expect("account")
        .clone()
}

#[test]
fn counts_and_prices() {
    assert_eq!(count(60.0), "60");
    assert_eq!(count(5881.0), "5,881");
    assert_eq!(count(35_400_000.0), "35.4M");
    assert_eq!(count(3_000_000.0), "3M");
    assert_eq!(count(828_000_000.0), "828M");
    assert_eq!(count(1_200_000_000.0), "1.2B");
    let o = fleet();
    assert_eq!(
        price_line(&o.catalog[0]).as_deref(),
        Some("$0.15 in · $0.60 out / 1M")
    );
    assert_eq!(
        price_line(&o.catalog[1]).as_deref(),
        Some("$2 in · $10 out / 1M")
    );
    let mut unread = o.catalog[0].clone();
    unread.input_per_mtok = None;
    assert_eq!(price_line(&unread), None);
}

#[test]
fn where_a_models_chats_go() {
    assert_eq!(
        model_use(DEEPSEEK, &fleet()),
        ModelUse::Routed {
            first: "build".into(),
            then: vec!["jonas".into(), "pat".into()],
            moved_from: None
        }
    );
    assert_eq!(model_use(KIMI, &fleet()), ModelUse::Off(Fix::Here));
    let no_cloud = overview(
        vec![account("a", json!({"hasCloud": false}))],
        json!([{"model": KIMI, "accountId": null}]),
    );
    assert_eq!(
        model_use(KIMI, &no_cloud),
        ModelUse::Off(Fix::NeedsClientId)
    );
    let stopped_only = overview(
        vec![suspended()],
        json!([{"model": DEEPSEEK, "accountId": null}]),
    );
    assert_eq!(model_use(DEEPSEEK, &stopped_only), ModelUse::Nobody);
}

#[test]
fn standings_name_the_account_in_use_and_the_backups() {
    let o = fleet();
    assert_eq!(
        stopped(&row(&o, "spare")),
        Some(Some("balance below zero".to_string()))
    );
    let s = standings(&o, 0);
    assert_eq!(
        s["spare"],
        Standing {
            text: "Suspended by Verda: balance below zero".into(),
            tone: StandingTone::Bad
        }
    );
    assert_eq!(
        s["build"],
        Standing {
            text: "Chats use this one".into(),
            tone: StandingTone::Good
        }
    );
    assert_eq!(
        s["jonas"],
        Standing {
            text: "Backup 1".into(),
            tone: StandingTone::Quiet
        }
    );
    assert_eq!(
        s["pat"],
        Standing {
            text: "Backup 2 · never used".into(),
            tone: StandingTone::Quiet
        }
    );
}

#[test]
fn two_accounts_sharing_the_chats_name_their_model() {
    let o = overview(
        vec![
            account("a", json!({"isMain": true})),
            account(
                "b",
                json!({"models": [{"code": DEEPSEEK, "state": "off"}, {"code": KIMI, "state": "on"}]}),
            ),
        ],
        json!([{"model": DEEPSEEK, "accountId": "a"}, {"model": KIMI, "accountId": "b", "moved": true}]),
    );
    assert_eq!(
        standings(&o, 0)["b"].text,
        "Chats use this one for Kimi K3.1 Pro"
    );
}

#[test]
fn a_missing_key_and_a_refused_key() {
    let o = overview(
        vec![
            account("nokey", json!({"hasKey": false, "keyCheck": null})),
            account(
                "badkey",
                json!({"keyCheck": {"ok": false, "error": "Verda did not accept this chat key.", "code": null}}),
            ),
        ],
        json!([]),
    );
    let s = standings(&o, 0);
    assert_eq!(s["nokey"].text, "No chat key, so chats skip this account");
    assert_eq!(
        (s["badkey"].text.as_str(), s["badkey"].tone),
        ("Chat key refused", StandingTone::Bad)
    );
}

#[test]
fn limits_once_when_alike_and_per_model_when_not() {
    let o = fleet();
    assert_eq!(
        limits(&row(&o, "build"), &o),
        Some((
            "Tier 1: 60 requests and 3M tokens a minute, per model.".into(),
            Some("Tier 2 would give 300 and 10M.".into())
        ))
    );
    let mut differ = row(&o, "build");
    differ.cloud.as_mut().expect("cloud").rate_limits[1].rpm = Some(40.0);
    assert_eq!(
        limits(&differ, &o).expect("limits").0,
        "Tier 1: DeepSeek V4.1 Flash 1017 60 requests and 3M tokens a minute; Kimi K3.1 Pro 40 requests and 3M tokens a minute."
    );
    let mut none = row(&o, "build");
    none.cloud = None;
    assert_eq!(limits(&none, &o), None);
}

#[test]
fn use_and_dates() {
    let o = fleet();
    let usage = row(&o, "build").cloud.and_then(|c| c.usage).expect("usage");
    assert_eq!(
        usage_line(&usage),
        "5,881 requests · 35.4M new tokens · 828M cached · 5.3M written"
    );
    assert_eq!(
        usage_line(&Default::default()),
        "No requests in the last 30 days"
    );
    // 2026-11-28T12:00:00Z
    let now = 1_795_867_200_000;
    assert_eq!(key_date("2026-11-18T08:43:35.551Z", now), "18 Nov");
    assert_eq!(key_date("2025-02-09T00:00:00Z", now), "9 Feb 2025");
    assert_eq!(key_date("", now), "");
}

#[test]
fn switching_asks_to_turn_on_and_to_leave_the_account_in_use() {
    let o = fleet();
    assert_eq!(
        flip_question(&o, "jonas", KIMI, true).as_deref(),
        Some("Turn Kimi K3.1 Pro on for jonas? Verda needs $1 in the account.")
    );
    assert_eq!(flip_question(&o, "jonas", DEEPSEEK, false), None);
    assert_eq!(
        flip_question(&o, "build", DEEPSEEK, false).as_deref(),
        Some("Chats use build for DeepSeek V4.1 Flash 1017. Turn it off? Chats move to jonas.")
    );
}
